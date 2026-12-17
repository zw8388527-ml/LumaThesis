//! Generate labelled, side-by-side views. Poppler rasterizes only PDF inputs.
use super::{pretty, svg::options};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};
use svg2pdf::{
    ConversionOptions, PageOptions,
    usvg::{ImageKind, Node, Options, Tree},
};

#[derive(clap::Args)]
pub struct Comparison {
    /// New output PDF. Existing paths will be refused.
    #[arg(long)]
    output: PathBuf,
    /// Repeat at least twice. PDF pages are rendered by pdftoppm at 144 dpi.
    #[arg(long,num_args=3,value_names=["ROLE_LABEL","FILE","PAGE"],required=true)]
    view: Vec<String>,
    #[arg(long, default_value_t = 160.)]
    view_width_mm: f32,
    /// One-based view index, then displayed-page points from the top left.
    /// Cropping changes visibility only. Never use it to redact information.
    #[arg(long,num_args=5,value_names=["VIEW","X0","Y0","X1","Y1"])]
    clip: Vec<String>,
    /// Also save this labelled view at identical scale.
    #[arg(long,num_args=2,value_names=["VIEW","PDF"])]
    export_view: Vec<String>,
}

struct View {
    image: ImageKind,
    label: Vec<String>,
    locator: Vec<String>,
    size: (f32, f32),
    clip: [f32; 4],
    height: f32,
    record: Value,
}

fn load_image(
    path: &Path,
    page: u32,
    opts: &Options<'_>,
) -> Result<(ImageKind, f32, f32, &'static str)> {
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    ensure!(
        page > 0 && (ext == "pdf" || page == 1),
        "page {page} is absent from {}",
        path.display()
    );
    if ext == "svg" {
        let svg = Tree::from_data(&fs::read(path)?, opts)?;
        ensure!(
            !svg.root().children().is_empty(),
            "SVG contains no supported visible elements"
        );
        let size = svg.size();
        return Ok((
            ImageKind::SVG(svg),
            size.width() * 0.75,
            size.height() * 0.75,
            "svg",
        ));
    }
    let (bytes, mime, scale, rendering) = match ext.as_str() {
        "png" => (fs::read(path)?, "png", 0.75, "png"),
        "jpg" | "jpeg" => (fs::read(path)?, "jpeg", 0.75, "jpeg"),
        "pdf" => {
            let tmp = tempfile::tempdir()?;
            let out = tmp.path().join("page");
            let page = page.to_string();
            let result = Command::new("pdftoppm")
                .args([
                    "-cropbox",
                    "-f",
                    &page,
                    "-l",
                    &page,
                    "-singlefile",
                    "-r",
                    "144",
                    "-png",
                ])
                .arg(path)
                .arg(&out)
                .output()
                .context("PDF inputs require pdftoppm (Poppler)")?;
            ensure!(
                result.status.success(),
                "cannot render page {page}: {}",
                String::from_utf8_lossy(&result.stderr)
            );
            (
                fs::read(out.with_extension("png"))?,
                "png",
                0.5,
                "pdf-raster-144dpi",
            )
        }
        _ => bail!("expected SVG, JPEG, PNG or PDF: {}", path.display()),
    };
    // Let usvg recognize raster dimensions using the same parser as our PDF writer.
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"><image id="img" xlink:href="data:image/{mime};base64,{}"/></svg>"#,
        STANDARD.encode(bytes)
    );
    let tree = Tree::from_str(&svg, opts)?;
    let image = match tree.node_by_id("img") {
        Some(Node::Group(g)) => g.children().first(),
        item => item,
    };
    let Some(Node::Image(img)) = image else {
        bail!("invalid image: {}", path.display())
    };
    let size = img.size();
    Ok((
        img.kind().clone(),
        size.width() * scale,
        size.height() * scale,
        rendering,
    ))
}

fn wrap(text: &str, width: f32, size: f32) -> Vec<String> {
    let mut lines = vec![];
    for paragraph in text.lines() {
        let mut line = String::new();
        let mut len = 0.;
        for ch in paragraph.chars() {
            let advance = size * if ch.is_ascii() { 0.70 } else { 1.04 };
            if !line.is_empty() && len + advance > width {
                lines.push(std::mem::take(&mut line));
                len = 0.;
            }
            line.push(ch);
            len += advance;
        }
        lines.push(line);
    }
    lines
}

fn compose(views: &[&View], font_opts: &Options<'_>, width: f32, header: f32) -> Result<Vec<u8>> {
    let height = views.iter().map(|v| v.height).fold(0., f32::max) + header + 36.;
    let total = (width + 18.) * views.len() as f32 + 18.;
    ensure!(
        height <= 14400. && total <= 14400.,
        "comparison exceeds a 200-inch PDF page"
    );
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{total}" height="{height}" font-family="sans-serif">"#
    );
    for (i, v) in views.iter().enumerate() {
        let x = 18. + i as f32 * (width + 18.);
        let mut y = 29.;
        for (lines, size, color, step) in [
            (&v.label, 11, "#152b41", 16.),
            (&v.locator, 8, "#3e5262", 12.),
        ] {
            for line in lines {
                svg.push_str(&format!(
                    r#"<text x="{x}" y="{y}" fill="{color}" font-size="{size}">{}</text>"#,
                    quick_xml::escape::escape(line)
                ));
                y += step;
            }
        }
        let y = header + 18.;
        let [left, top, right, _] = v.clip;
        let scale = width / (right - left);
        let (ix, iy) = (x - left * scale, y - top * scale);
        let (iw, ih) = (v.size.0 * scale, v.size.1 * scale);
        ensure!(
            [ix, iy, iw, ih, v.height].iter().all(|x| x.is_finite()),
            "clip scale exceeds numeric limits"
        );
        svg.push_str(&format!(r##"<defs><clipPath id="clip{i}"><rect x="{x}" y="{y}" width="{width}" height="{}"/></clipPath></defs>
<g clip-path="url(#clip{i})"><image id="item{i}" xlink:href="view{i}" x="{ix}" y="{iy}" width="{iw}" height="{ih}"/></g>"##,v.height));
    }
    svg.push_str("</svg>");
    let mut opts = Options {
        fontdb: font_opts.fontdb.clone(),
        font_family: font_opts.font_family.clone(),
        ..Options::default()
    };
    opts.image_href_resolver.resolve_string = Box::new(|href, _| {
        let index = href.strip_prefix("view")?.parse::<usize>().ok()?;
        Some(views.get(index)?.image.clone())
    });
    let tree = Tree::from_str(&svg, &opts)?;
    for i in 0..views.len() {
        ensure!(
            tree.node_by_id(&format!("item{i}")).is_some(),
            "view {} could not be embedded",
            i + 1
        );
    }
    svg2pdf::to_pdf(&tree, ConversionOptions::default(), PageOptions::default())
        .map_err(|e| anyhow::anyhow!("PDF conversion failed: {e}"))
}

fn indices(
    values: &[String],
    step: usize,
    count: usize,
    kind: &str,
) -> Result<BTreeMap<usize, Vec<String>>> {
    let mut result = BTreeMap::new();
    for args in values.chunks_exact(step) {
        let index = args[0].parse::<usize>()?;
        ensure!(
            (1..=count).contains(&index),
            "{kind} index must be between 1 and {count}"
        );
        ensure!(
            result.insert(index, args[1..].to_vec()).is_none(),
            "duplicate {kind} for view {index}"
        );
    }
    Ok(result)
}

impl Comparison {
    pub fn run(self) -> Result<bool> {
        let n = self.view.len() / 3;
        ensure!(n >= 2, "supply at least two labelled views");
        let width = self.view_width_mm * 72. / 25.4;
        ensure!(
            width.is_finite() && width >= 12.0,
            "view width must be finite and allow space for labels (at least 12 pt)"
        );
        let clips = indices(&self.clip, 5, n, "clip")?;
        let exports = indices(&self.export_view, 2, n, "export")?;
        let mut destinations = vec![(0, std::path::absolute(&self.output)?)];
        for (&index, file) in &exports {
            destinations.push((index, std::path::absolute(&file[0])?))
        }
        let mut names = HashSet::new();
        for (_, dest) in &destinations {
            ensure!(
                dest.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("pdf")),
                "output must be a PDF"
            );
            ensure!(
                !dest.try_exists()? && !dest.is_symlink(),
                "choose a new output path: {}",
                dest.display()
            );
            ensure!(
                names.insert(dest)
                    && !destinations
                        .iter()
                        .any(|(_, p)| p != dest && p.starts_with(dest)),
                "duplicate or overlapping output paths"
            );
        }
        let opts = options();
        ensure!(
            opts.fontdb.faces().next().is_some(),
            "install a system font to display source labels"
        );
        let mut views = vec![];
        for (i, args) in self.view.as_chunks::<3>().0.iter().enumerate() {
            let index = i + 1;
            let src = Path::new(&args[1])
                .canonicalize()
                .with_context(|| args[1].to_string())?;
            let page = args[2].parse::<u32>()?;
            ensure!(
                src.is_file() && !args[0].trim().is_empty(),
                "each view needs a label and a local file"
            );
            let (image, w, h, rendering) = load_image(&src, page, &opts)?;
            let frame = [0., 0., w, h];
            let mut clip = frame;
            let mut locator = format!(
                "{} | page {page}",
                src.file_name().unwrap_or_default().to_string_lossy()
            );
            if let Some(coords) = clips.get(&index) {
                for (j, coord) in coords.iter().enumerate() {
                    clip[j] = coord.parse()?
                }
                let [x0, y0, x1, y1] = clip;
                ensure!(
                    0. <= x0 && x0 < x1 && x1 <= w && 0. <= y0 && y0 < y1 && y1 <= h,
                    "clip for view {index} must be inside {frame:?}"
                );
                locator.push_str(&format!(" | clip pt: {}", coords.join(", ")));
            }
            let height = width * (clip[3] - clip[1]) / (clip[2] - clip[0]);
            ensure!(height.is_finite() && height > 0., "invalid clipped height");
            let record = json!({
                "label":args[0],"source":src,"page":page,"source_page_rect_pt":frame,
                "clip_rect_pt":clips.get(&index).map(|_|clip),"rendering":rendering,
                "coordinate_system":"displayed page; top-left origin; x right, y down; pt=1/72 inch",
                "export_file":exports.get(&index).map(|v|&v[0]),
            });
            views.push(View {
                image,
                clip,
                size: (w, h),
                height,
                record,
                label: wrap(&args[0], width, 11.),
                locator: wrap(&locator, width, 8.),
            });
        }
        let header = views
            .iter()
            .map(|v| (v.label.len() * 16 + v.locator.len() * 12) as f32)
            .fold(0., f32::max)
            + 12.;
        for (i, v) in views.iter_mut().enumerate() {
            let x = 18. + (width + 18.) * i as f32;
            let y = 18. + header;
            v.record["placed_rect_pt"] = json!([x, y, x + width, y + v.height]);
        }
        let mut files = vec![];
        for (i, dest) in destinations {
            let selection = if i == 0 {
                views.iter().collect::<Vec<_>>()
            } else {
                vec![&views[i - 1]]
            };
            files.push((dest, compose(&selection, &opts, width, header)?));
        }
        // Stage every file before publishing. persist_noclobber refuses races.
        let mut staged = vec![];
        let mut real_paths = HashSet::new();
        for (dest, pdf) in files {
            let parent = dest.parent().context("invalid destination directory")?;
            fs::create_dir_all(parent)?;
            let canonical = parent
                .canonicalize()?
                .join(dest.file_name().context("missing output filename")?);
            ensure!(real_paths.insert(canonical), "duplicate output paths");
            let mut temp = tempfile::NamedTempFile::new_in(parent)?;
            temp.write_all(&pdf)?;
            staged.push((temp, dest));
        }
        for (temp, dest) in staged {
            temp.persist_noclobber(dest)?;
        }
        let records = views.into_iter().map(|v| v.record).collect::<Vec<_>>();
        print!(
            "{}",
            pretty(
                &json!({"status":"created","output":self.output.canonicalize()?,"views":records,"view_width_mm":self.view_width_mm,"review":"Not performed. Inspect the PDF and original views."})
            )?
        );
        Ok(true)
    }
}
