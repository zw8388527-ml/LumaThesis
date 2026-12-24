//! Dependency-free at runtime. The same parsed Markdown feeds both writers.
use super::{
    re,
    word::{self, A, R, W, WP},
};
use anyhow::{Context, Result, bail, ensure};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};
use zip::{ZipWriter, write::SimpleFileOptions};

#[derive(Default, Serialize)]
struct Span {
    text: String,
    bold: bool,
    italic: bool,
    code: bool,
}
#[derive(Serialize)]
enum Block {
    Heading(u8, Vec<Span>),
    Paragraph(Vec<Span>),
    Table(Vec<Vec<Vec<Span>>>),
    Image {
        file: String,
        caption: String,
        width: u32,
        height: u32,
    },
    Rule,
}

fn parse(s: &str, base: &Path, out: &Path, inputs: &mut Vec<PathBuf>) -> Result<Vec<Block>> {
    ensure!(
        !re(r"(?m)^\s*---\s*\n\w+:|\[@[\w:.+-]+").is_match(s),
        "Use --engine pandoc with YAML metadata or citations"
    );
    let mut result = Vec::new();
    let mut row = Vec::new();
    let mut table = Vec::new();
    let mut spans: Vec<Span> = Vec::new();
    let mut lists = Vec::new();
    let mut image = None;
    let mut link = None;
    let mut in_table = false;
    let (mut bold, mut italic, mut code) = (0usize, 0usize, false);
    let push = |result: &mut Vec<Block>, spans: &mut Vec<Span>| {
        if !spans.is_empty() {
            result.push(Block::Paragraph(std::mem::take(spans)));
        }
    };
    for e in Parser::new_ext(s, Options::ENABLE_TABLES | Options::ENABLE_MATH) {
        match e {
            Event::Start(Tag::Heading { .. }) => push(&mut result, &mut spans),
            Event::End(TagEnd::Heading(level)) => {
                result.push(Block::Heading(level as u8, std::mem::take(&mut spans)))
            }
            Event::Start(Tag::List(n)) => {
                push(&mut result, &mut spans);
                lists.push(n);
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                let prefix = if let Some(Some(n)) = lists.last_mut() {
                    let p = format!("{n}. ");
                    *n = n.saturating_add(1);
                    p
                } else {
                    "• ".to_string()
                };
                spans.push(Span {
                    text: prefix,
                    ..Default::default()
                });
            }
            Event::Start(Tag::CodeBlock(_)) => code = true,
            Event::End(TagEnd::CodeBlock) => {
                code = false;
                push(&mut result, &mut spans);
            }
            Event::Start(Tag::Table(_)) => in_table = true,
            Event::Start(Tag::Strong | Tag::TableHead) => bold += 1,
            Event::End(TagEnd::Strong) => bold -= 1,
            Event::Start(Tag::Emphasis | Tag::BlockQuote(_)) => italic += 1,
            Event::End(TagEnd::Emphasis | TagEnd::BlockQuote(_)) => italic -= 1,
            Event::End(TagEnd::Paragraph | TagEnd::Item) => push(&mut result, &mut spans),
            Event::Text(t) => spans.push(Span {
                text: t.into_string(),
                bold: bold > 0,
                italic: italic > 0,
                code,
            }),
            Event::Code(t) => spans.push(Span {
                text: t.into_string(),
                bold: bold > 0,
                italic: italic > 0,
                code: true,
            }),
            Event::SoftBreak | Event::HardBreak => spans.push(Span {
                text: if matches!(e, Event::HardBreak) {
                    "\n"
                } else {
                    " "
                }
                .into(),
                ..Default::default()
            }),
            Event::Rule => result.push(Block::Rule),
            Event::Start(Tag::Link { dest_url, .. }) => {
                // Keep URLs visible and inert in the portable writer.
                link = Some(dest_url.into_string());
            }
            Event::End(TagEnd::Link) => {
                if let Some(url) = link.take()
                    && spans.last().is_none_or(|s| s.text != url)
                {
                    spans.push(Span {
                        text: format!(" ({url})"),
                        ..Default::default()
                    });
                }
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                ensure!(
                    image.is_none() && link.is_none() && !in_table,
                    "Use --engine pandoc for linked or nested images"
                );
                push(&mut result, &mut spans);
                image = Some(dest_url.into_string());
            }
            Event::End(TagEnd::Image) => {
                let url = image.take().context("Image without a source")?;
                let path = base
                    .join(url.replace("%20", " "))
                    .canonicalize()
                    .with_context(|| format!("Missing local image: {url}"))?;
                ensure!(
                    path.starts_with(base) && path.is_file(),
                    "Images must be local files under the manuscript directory"
                );
                ensure!(
                    path.metadata()?.len() <= 32 * 1024 * 1024,
                    "PNG exceeds 32 MiB"
                );
                let data = fs::read(&path)?;
                inputs.push(path);
                let (width, height) = word::png_size(&data)
                    .context("Use local PNG images, or --engine pandoc for other image formats")?;
                let file = format!("assets/{:x}.png", Sha256::digest(&data));
                fs::create_dir_all(out.join("assets"))?;
                fs::write(out.join(&file), data)?;
                let caption = spans.drain(..).map(|s| s.text).collect::<String>();
                result.push(Block::Image {
                    file,
                    caption,
                    width,
                    height,
                });
            }
            Event::End(TagEnd::TableCell) => row.push(std::mem::take(&mut spans)),
            Event::End(TagEnd::TableHead | TagEnd::TableRow) => {
                if matches!(e, Event::End(TagEnd::TableHead)) {
                    bold -= 1;
                }
                table.push(std::mem::take(&mut row));
            }
            Event::End(TagEnd::Table) => {
                in_table = false;
                ensure!(!table.is_empty(), "Missing table header");
                result.push(Block::Table(std::mem::take(&mut table)));
            }
            Event::Html(_)
            | Event::InlineHtml(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_) => bail!("Use --engine pandoc for math or embedded HTML"),
            _ => (),
        }
    }
    push(&mut result, &mut spans);
    ensure!(!result.is_empty(), "Manuscript is empty");
    Ok(result)
}

fn escape_tex(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '\\' => out.push_str(r"\textbackslash{}"),
            '&' | '%' | '$' | '#' | '_' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            }
            '~' => out.push_str(r"\textasciitilde{}"),
            '^' => out.push_str(r"\textasciicircum{}"),
            '•' => out.push_str(r"\textbullet{}"),
            '\n' => out.push_str("\\\\\n"),
            _ => out.push(c),
        }
    }
    out
}
fn tex_spans(spans: &[Span]) -> String {
    spans
        .iter()
        .map(|s| {
            let mut t = escape_tex(&s.text);
            if s.code {
                t = format!(r"\texttt{{{t}}}");
            }
            if s.italic {
                t = format!(r"\emph{{{t}}}");
            }
            if s.bold {
                t = format!(r"\textbf{{{t}}}");
            }
            t
        })
        .collect()
}
fn latex(blocks: &[Block], zh: bool) -> String {
    let class = if zh { "ctexart" } else { "article" };
    let mut s = format!(
        "\\documentclass[11pt]{{{class}}}\n\\usepackage{{graphicx}}\n\\usepackage[margin=1in]{{geometry}}\n"
    );
    let title = matches!(blocks.first(), Some(Block::Heading(1, _)));
    if let Some(Block::Heading(1, t)) = blocks.first() {
        s.push_str(&format!(
            "\\title{{{}}}\n\\author{{}}\n\\date{{}}\n",
            tex_spans(t)
        ));
    }
    s.push_str("\\begin{document}\n");
    if title {
        s.push_str("\\maketitle\n");
    }
    for block in &blocks[usize::from(title)..] {
        match block{
            Block::Heading(level,t)=>{
                let cmd=match level.saturating_sub(u8::from(title)){0|1=>"section",2=>"subsection",3=>"subsubsection",_=>"paragraph"};
                s.push_str(&format!("\\{cmd}*{{{}}}",tex_spans(t)));
            }
            Block::Paragraph(t)=>s.push_str(&tex_spans(t)),
            Block::Rule=>s.push_str("\\par\\noindent\\rule{\\linewidth}{0.4pt}"),
            Block::Table(rows)=>{
                s.push_str(&format!("\\begin{{center}}\n\\begin{{tabular}}{{{}}}\n\\hline\n","l".repeat(rows[0].len())));
                for (index,row) in rows.iter().enumerate(){
                    s.push_str(&row.iter().map(|c|tex_spans(c)).collect::<Vec<_>>().join(" & "));
                    s.push_str(" \\\\\n");
                    if index==0{s.push_str("\\hline\n");}
                }
                s.push_str("\\hline\n\\end{tabular}\n\\end{center}");
            }
            Block::Image{file,caption,..}=>s.push_str(&format!("\\begin{{figure}}[htbp]\n\\centering\n\\includegraphics[width=0.9\\linewidth,height=0.72\\textheight,keepaspectratio]{{{file}}}\n\\caption{{{}}}\n\\end{{figure}}",escape_tex(caption))),
        }
        s.push_str("\n\n");
    }
    s.push_str("\\end{document}\n");
    s
}

fn esc(s: &str) -> String {
    quick_xml::escape::escape(s).into_owned()
}
fn paragraph(spans: &[Span], style: &str) -> String {
    let mut p = format!(r#"<w:p><w:pPr><w:pStyle w:val="{style}"/></w:pPr>"#);
    for s in spans {
        p.push_str("<w:r><w:rPr>");
        if s.bold {
            p.push_str("<w:b/>");
        }
        if s.italic {
            p.push_str("<w:i/>");
        }
        if s.code {
            p.push_str(r#"<w:rFonts w:ascii="Courier New" w:hAnsi="Courier New"/>"#);
        }
        p.push_str("</w:rPr>");
        for (i, line) in s.text.split('\n').enumerate() {
            if i > 0 {
                p.push_str("<w:br/>");
            }
            p.push_str(&format!(r#"<w:t xml:space="preserve">{}</w:t>"#, esc(line)));
        }
        p.push_str("</w:r>");
    }
    p.push_str("</w:p>");
    p
}
fn picture(id: usize, name: &str, width: u32, height: u32, caption: &str) -> String {
    let ratio = 5_200_000_f64.min(6_700_000. * width as f64 / height as f64);
    let cx = ratio.round().max(1.) as u64;
    let cy = (ratio * height as f64 / width as f64).round().max(1.) as u64;
    let alt = esc(caption);
    format!(
        r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:drawing>
    <wp:inline><wp:extent cx="{cx}" cy="{cy}"/><wp:docPr id="{id}" name="Figure {id}" descr="{alt}"/>
    <a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">
    <pic:pic><pic:nvPicPr><pic:cNvPr id="{id}" name="{name}"/><pic:cNvPicPr/></pic:nvPicPr>
    <pic:blipFill><a:blip r:embed="img{id}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>
    <pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr>
    </pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
    )
}
fn docx(blocks: &[Block], out: &Path, path: &Path) -> Result<()> {
    let mut writer = ZipWriter::new(File::create(path)?);
    let mut part = |name: &str, bytes: &[u8]| -> Result<()> {
        writer.start_file(name, SimpleFileOptions::default())?;
        writer.write_all(bytes)?;
        Ok(())
    };
    const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    part("[Content_Types].xml",br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
        <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
        <Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/>
        <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
        <Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#)?;
    part("_rels/.rels",format!(r#"<Relationships xmlns="{PACKAGE}"><Relationship Id="main" Type="{R}/officeDocument" Target="word/document.xml"/></Relationships>"#).as_bytes())?;
    let mut styles = format!(
        r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:pPr><w:spacing w:after="130" w:line="300" w:lineRule="auto"/></w:pPr><w:rPr><w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:eastAsia="SimSun"/><w:sz w:val="23"/></w:rPr></w:style>"#
    );
    for (i, (id, size)) in [
        ("Title", 38),
        ("Heading1", 30),
        ("Heading2", 26),
        ("Heading3", 24),
        ("Caption", 21),
    ]
    .iter()
    .enumerate()
    {
        let format = if i == 4 { "<w:i/>" } else { "<w:b/>" };
        let props = if i == 0 || i == 4 {
            r#"<w:jc w:val="center"/>"#.to_owned()
        } else {
            format!(r#"<w:outlineLvl w:val="{}"/>"#, i - 1)
        };
        styles.push_str(&format!(r#"<w:style w:type="paragraph" w:styleId="{id}"><w:name w:val="{id}"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:pPr><w:keepNext/><w:spacing w:before="180" w:after="100"/>{props}</w:pPr><w:rPr>{format}<w:sz w:val="{size}"/></w:rPr></w:style>"#));
    }
    styles.push_str("</w:styles>");
    part("word/styles.xml", styles.as_bytes())?;
    let mut rels = format!(
        r#"<Relationships xmlns="{PACKAGE}"><Relationship Id="styles" Type="{R}/styles" Target="styles.xml"/>"#
    );
    let mut doc = format!(
        r#"<w:document xmlns:w="{W}" xmlns:a="{A}" xmlns:r="{R}" xmlns:wp="{WP}" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:body>"#
    );
    let mut number = 0;
    let titled = matches!(blocks.first(), Some(Block::Heading(1, _)));
    for (i, block) in blocks.iter().enumerate() {
        match block {
            Block::Heading(level, t) => {
                let style = if i == 0 && titled {
                    "Title"
                } else {
                    match level.saturating_sub(u8::from(titled)) {
                        0 | 1 => "Heading1",
                        2 => "Heading2",
                        _ => "Heading3",
                    }
                };
                doc.push_str(&paragraph(t, style));
            }
            Block::Paragraph(t) => doc.push_str(&paragraph(t, "Normal")),
            Block::Rule => doc.push_str(
                r#"<w:p><w:pPr><w:pBdr><w:bottom w:val="single" w:sz="6"/></w:pBdr></w:pPr></w:p>"#,
            ),
            Block::Table(rows) => {
                doc.push_str(r#"<w:tbl><w:tblPr><w:tblW w:w="5000" w:type="pct"/><w:tblBorders><w:top w:val="single" w:sz="8"/><w:bottom w:val="single" w:sz="8"/></w:tblBorders></w:tblPr><w:tblGrid>"#);
                let width = 9000 / rows[0].len().max(1);
                for _ in &rows[0] {
                    doc.push_str(&format!(r#"<w:gridCol w:w="{width}"/>"#));
                }
                doc.push_str("</w:tblGrid>");
                for (index, row) in rows.iter().enumerate() {
                    doc.push_str("<w:tr><w:trPr><w:cantSplit/>");
                    if index == 0 {
                        doc.push_str("<w:tblHeader/>");
                    }
                    doc.push_str("</w:trPr>");
                    for cell in row {
                        doc.push_str(&format!(r#"<w:tc><w:tcPr><w:tcW w:w="{width}" w:type="dxa"/></w:tcPr>{}</w:tc>"#,paragraph(cell,"Normal")));
                    }
                    doc.push_str("</w:tr>");
                }
                doc.push_str("</w:tbl><w:p/>");
            }
            Block::Image {
                file,
                caption,
                width,
                height,
            } => {
                number += 1;
                let name = format!("figure{number}.png");
                part(&format!("word/media/{name}"), &fs::read(out.join(file))?)?;
                rels.push_str(&format!(
                    r#"<Relationship Id="img{number}" Type="{R}/image" Target="media/{name}"/>"#
                ));
                doc.push_str(&picture(number, &name, *width, *height, caption));
                doc.push_str(&paragraph(
                    &[Span {
                        text: format!("Figure {number}. {caption}"),
                        ..Default::default()
                    }],
                    "Caption",
                ));
            }
        }
    }
    rels.push_str("</Relationships>");
    doc.push_str(r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:bottom="1440" w:left="1440" w:right="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr></w:body></w:document>"#);
    roxmltree::Document::parse(&doc)?;
    part("word/_rels/document.xml.rels", rels.as_bytes())?;
    part("word/document.xml", doc.as_bytes())?;
    writer.finish()?;
    Ok(())
}

pub(super) fn write(
    s: &str,
    base: &Path,
    out: &Path,
    stem: &str,
    word: bool,
    tex: bool,
    inputs: &mut Vec<PathBuf>,
) -> Result<()> {
    let blocks = parse(s, base, out, inputs)?;
    fs::write(
        out.join(format!("{stem}.semantic.json")),
        serde_json::to_vec_pretty(&blocks)?,
    )?;
    if word {
        docx(&blocks, out, &out.join(format!("{stem}.docx")))?;
    }
    if tex {
        fs::write(
            out.join(format!("{stem}.tex")),
            latex(&blocks, re(r"[一-鿿]").is_match(s)),
        )?;
    }
    Ok(())
}
