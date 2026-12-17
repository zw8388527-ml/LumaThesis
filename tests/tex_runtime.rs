//! Real engine tests use only cached assets. Negative preflight runs in CI.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_quilltrace"))
        .current_dir(dir)
        .args(["tex-resolve", "main.tex", "--output", "out"])
        .args(args)
        .output()
        .unwrap()
}

fn blocked(dir: &Path, args: &[&str], message: &str) {
    let result = run(dir, args);
    assert!(
        !result.status.success() && String::from_utf8_lossy(&result.stderr).contains(message),
        "{result:?}"
    );
    assert!(!dir.join("out").exists());
}

#[test]
fn refuses_unsafe_or_ambiguous_projects_before_running_the_engine() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let args = ["--allow-engine"];
    let write = |s: &str| fs::write(d.join("main.tex"), s).unwrap();
    write(r"\iftrue ok\fi");
    blocked(d, &[], "--allow-engine");
    blocked(
        d,
        &["--allow-engine", "--include", "../outside.tex"],
        "unsafe path",
    );
    blocked(d, &["--allow-engine", "--include", "MAIN.tex"], "reserved");
    blocked(d, &["--allow-engine", "--include", "main.pdf"], "reserved");
    for (src, msg) in [
        (r"\ifdefined\A\else\input{../secret}\fi", "unsafe path"),
        (r"\iftrue OK\else\write18{test}\fi", "unsupported I/O"),
        (
            r"\ifodd\value{page} X\else\input{\dynamic}\fi",
            "unsafe path",
        ),
        (r"\IfFileExists{/etc/file}{ok}{no}", "unsafe path"),
        (r"\iftrue ^^61\fi", "unsafe TeX escapes"),
        (r"\ifdefined\X no end", "unbalanced runtime condition"),
        (
            r"\ifdim\linewidth>10pt yes\else x\else y\fi",
            "unbalanced runtime condition",
        ),
        (r"\ifUnknown x\fi", "unsupported runtime predicate"),
        (
            r"\iftrue\addbibresource{https://example.com/refs.bib}\fi",
            "unsafe path",
        ),
        (r"\iftrue\input{C:/outside}\fi", "unsafe path"),
        (r"\iftrue\fi\fi", "unexpected"),
        (r"\verb|\iftrue|\relax %\ifodd", "no runtime conditions"),
    ] {
        write(src);
        blocked(d, &args, msg);
        assert_eq!(fs::read_to_string(d.join("main.tex")).unwrap(), src);
    }
    write(&format!("{}{}", "\\iftrue ".repeat(50), "\\fi ".repeat(50)));
    blocked(d, &args, "nested too deeply");
    fs::create_dir(d.join("out")).unwrap();
    fs::write(d.join("out/existing"), "keep").unwrap();
    assert!(!run(d, &args).status.success());
    assert_eq!(fs::read_to_string(d.join("out/existing")).unwrap(), "keep");
}

#[test]
#[ignore = "needs cached Tectonic, pdftotext and Pandoc"]
fn engine_measures_real_columns_and_pages_for_both_products() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let main = include_str!("../examples/runtime-tex/main.tex");
    let note = include_str!("../examples/runtime-tex/note.tex");
    fs::write(d.join("main.tex"), main).unwrap();
    fs::write(d.join("note.tex"), note).unwrap();
    fs::write(d.join("private.tex"), "outside grant").unwrap();
    let result = run(d, &["--allow-engine", "--word", "--include", "note.tex"]);
    assert!(result.status.success(), "{result:?}");
    let r: Value = serde_json::from_slice(&result.stdout).unwrap();
    let receipt: Value =
        serde_json::from_slice(&fs::read(d.join("out/runtime.json")).unwrap()).unwrap();
    assert_eq!(r, receipt);
    assert_eq!(r["observations"], 2);
    assert_eq!(r["decisions"].as_array().unwrap().len(), 7);
    assert_eq!(r["original_pdf_sha256"], r["pdf_sha256"]);
    let digest = |key: &str| format!("{:x}", Sha256::digest(fs::read(d.join(key)).unwrap()));
    assert_eq!(r["pdf_sha256"], digest("out/main.pdf"));
    assert_eq!(r["docx_sha256"], digest("out/main.docx"));
    assert_eq!(r["input_sha256"]["main.tex"], digest("main.tex"));
    assert_eq!(r["frozen_sha256"]["note.tex"], digest("out/note.tex"));
    assert_eq!(fs::read_to_string(d.join("main.tex")).unwrap(), main);
    assert!(!d.join("out/private.tex").exists());
    for (exe, args) in [
        ("pdftotext", &["out/main.pdf", "-"][..]),
        ("pandoc", &["-t", "plain", "out/main.docx"][..]),
    ] {
        let o = Command::new(exe)
            .current_dir(d)
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "{o:?}");
        let text = String::from_utf8(o.stdout)
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        for expected in [
            "comparison package is loaded",
            "has spare room",
            "Even leaf.",
        ] {
            assert!(text.contains(expected), "{text}")
        }
        for absent in [
            "Narrow page",
            "Odd leaf.",
            "No package.",
            "was omitted",
            "This note moved",
        ] {
            assert!(!text.contains(absent), "{text}")
        }
    }
}

#[test]
#[ignore = "needs cached Tectonic"]
fn a_macro_with_two_different_answers_has_distinct_calls() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fs::write(
        d.join("main.tex"),
        r"\documentclass{article}
\newcommand{\leaf}{\ifodd\value{page} Odd\else Even\fi}
\begin{document}
\leaf
\newpage
\leaf
\end{document}",
    )
    .unwrap();
    let result = run(d, &["--allow-engine"]);
    assert!(result.status.success(), "{result:?}");
    let frozen = fs::read_to_string(d.join("out/main.tex")).unwrap();
    assert!(!frozen.contains("ifodd"));
    assert!(frozen.find("Odd").unwrap() < frozen.find("Even").unwrap());
    let r: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(r["macro_calls"]["leaf"], 2);
    assert_eq!(r["decisions"][0]["choice"], 0);
    assert_eq!(r["decisions"][1]["choice"], 1);
}

#[test]
fn rejects_unsafe_generated_names_and_incomplete_loops_before_execution() {
    let tmp = tempfile::tempdir().unwrap();
    for (source, error) in [
        (r"\expandafter\def\csname input\endcsname{unsafe}", "path"),
        (r"\csname unknown\endcsname", "declaration"),
        (r"\def\looping{\iftrue\looping\fi}\looping", "recursive"),
        (r"\loop\ifodd1 X\else Y\fi", "repeat"),
        (r"\loop X\repeat", "test"),
    ] {
        fs::write(tmp.path().join("main.tex"), source).unwrap();
        blocked(tmp.path(), &["--allow-engine"], error);
    }
}

#[test]
#[ignore = "needs cached Tectonic, pdftotext and Pandoc"]
fn generated_calls_and_loop_visits_survive_both_exports() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let main = include_str!("../examples/runtime-tex/repeated.tex");
    fs::write(d.join("main.tex"), main).unwrap();
    let result = run(d, &["--allow-engine", "--word"]);
    assert!(result.status.success(), "{result:?}");
    let r: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(r["generated_names_in"][0], "main.tex");
    assert_eq!(r["original_pdf_sha256"], r["pdf_sha256"]);
    assert_eq!(r["macro_calls"]["labelpage"], 2);
    let nodes = r["decisions"].as_array().unwrap();
    for (cmd, events) in [
        ("loop", vec![4]),
        ("ifodd", vec![0, 1, 0, 1]),
        ("ifcase", vec![1, 3]),
    ] {
        let node = nodes
            .iter()
            .find(|n| n["command"] == cmd && n["sequence"] == serde_json::json!(events))
            .unwrap();
        assert_eq!(node["executions"], events.len());
    }
    assert_eq!(fs::read_to_string(d.join("main.tex")).unwrap(), main);
    let src = fs::read_to_string(d.join("out/main.tex")).unwrap();
    for absent in [
        "\\if",
        "\\csname",
        "\\repeat",
        "Missing group",
        "Second{}",
        "Later",
    ] {
        assert!(!src.contains(absent), "{src}");
    }
    for (exe, args) in [
        ("pdftotext", &["out/main.pdf", "-"][..]),
        ("pandoc", &["-t", "plain", "out/main.docx"][..]),
    ] {
        let o = Command::new(exe)
            .current_dir(d)
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "{o:?}");
        let text = String::from_utf8(o.stdout)
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        for s in [
            "First reading: Morning.",
            "Second reading: Afternoon.",
            "Odd, Large, Small.",
            "First reading. Paired reading. Third reading. Paired reading.",
        ] {
            assert!(text.contains(s), "{text}");
        }
    }
}

#[test]
#[ignore = "needs cached Tectonic"]
fn repeated_inputs_choose_different_branches_without_rewriting_the_original() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fs::write(
        d.join("main.tex"),
        r"\documentclass{article}
\begin{document}
\input{leaf}
\newpage
\input{leaf.tex}
\end{document}",
    )
    .unwrap();
    let leaf = r"\ifodd\value{page} Odd\else Even\fi";
    fs::write(d.join("leaf.tex"), leaf).unwrap();
    let result = run(d, &["--allow-engine", "--include", "leaf.tex"]);
    assert!(result.status.success(), "{result:?}");
    let r: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(r["input_copies"]["qt-repeat-1.tex"], "leaf.tex");
    assert!(r["input_sha256"]["qt-repeat-1.tex"].is_null());
    assert_eq!(r["original_pdf_sha256"], r["pdf_sha256"]);
    assert_eq!(fs::read_to_string(d.join("leaf.tex")).unwrap(), leaf);
    for (file, word) in [("leaf.tex", "Odd"), ("qt-repeat-1.tex", "Even")] {
        assert_eq!(
            fs::read_to_string(d.join("out").join(file)).unwrap().trim(),
            word
        );
    }
}

#[test]
fn unapproved_names_unbounded_recursion_and_invalid_delays_fail_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fs::write(
        d.join("defs.tex"),
        r"\def\prefix{row}\expandafter\def\csname rowA\endcsname{Here}",
    )
    .unwrap();
    let file = |s: &str| fs::write(d.join("main.tex"), s).unwrap();
    file(r"\input{defs}\csname rowA\endcsname");
    blocked(d, &["--allow-engine"], "declaration");
    for (src, reason) in [
        (r"\csname rowA\endcsname\input{defs}", "declaration"),
        (
            r"\iffalse\input{defs}\fi\csname rowA\endcsname",
            "declaration",
        ),
        (r"{\input{defs}}\csname rowA\endcsname", "declaration"),
        (
            r"\input{defs}\expandafter\def\csname write\endcsname{x}",
            "unsupported I/O",
        ),
        (r"\def\a{\b}\def\b{\a}\a", "recursive"),
        (r"\begingroup\aftergroup\foo", "unclosed delayed"),
        (
            r"\afterassignment\foo\bar{bad}",
            "unsupported delayed assignment",
        ),
        (r"\AtBeginDocument{\input{../private}}", "unsafe path"),
        (r"\AtBeginDocument{Never}", "never reached"),
        (r"\AtEndDocument{\write18{test}}", "unsupported I/O"),
    ] {
        file(src);
        blocked(d, &["--allow-engine", "--include", "defs.tex"], reason);
        assert_eq!(fs::read_to_string(d.join("main.tex")).unwrap(), src);
    }
}

#[test]
#[ignore = "needs cached Tectonic, pdftotext and Pandoc"]
fn guarded_recursion_delayed_controls_and_ordered_names_in_both_exports() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let sources = [
        (
            "main.tex",
            include_str!("../examples/runtime-tex/advanced.tex"),
        ),
        (
            "definitions.tex",
            include_str!("../examples/runtime-tex/definitions.tex"),
        ),
        (
            "fragment.tex",
            include_str!("../examples/runtime-tex/fragment.tex"),
        ),
    ];
    for (file, src) in sources {
        fs::write(d.join(file), src).unwrap();
    }
    // The grants are deliberately in reverse order.
    let result = run(
        d,
        &[
            "--allow-engine",
            "--include",
            "fragment.tex",
            "--include",
            "definitions.tex",
            "--word",
        ],
    );
    assert!(result.status.success(), "{result:?}");
    let r: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(r["original_pdf_sha256"], r["pdf_sha256"]);
    assert_eq!(
        r["recursive_macros"],
        serde_json::json!(["descend", "roundA", "roundB"])
    );
    assert_eq!(r["generated_names_in"].as_array().unwrap().len(), 3);
    assert_eq!(r["macro_calls"]["descend"], 5);
    for hook in [
        "begindocument",
        "begindocument/end",
        "enddocument",
        "aftergroup",
        "afterassignment",
    ] {
        assert_eq!(r["delayed_actions"][hook], 1);
    }
    for (file, src) in sources {
        assert_eq!(fs::read_to_string(d.join(file)).unwrap(), src);
        let frozen = fs::read_to_string(d.join("out").join(file)).unwrap();
        for forbidden in [
            "QtRuntimeRecursionBoundary",
            "\\csname",
            "\\ifnum",
            "\\aftergroup",
            "\\AtBeginDocument",
            "\\AtEndDocument",
            "\\AddToHook",
        ] {
            assert!(!frozen.contains(forbidden), "{frozen}");
        }
    }
    for (cmd, args) in [
        ("pdftotext", &["out/main.pdf", "-"][..]),
        ("pandoc", &["-t", "plain", "out/main.docx"][..]),
    ] {
        let output = Command::new(cmd)
            .args(args)
            .current_dir(d)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let text = String::from_utf8(output.stdout)
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let mut tail = text.as_str();
        for expected in [
            "Opening check on page one.",
            "4, 3, 2, 1, done.",
            "ABABAstop.",
            "first value is amber.",
            "next value is blue.",
            "shared definition is available.",
            "Even group.",
            "assigned label is ready.",
            "Closing check on page two.",
        ] {
            tail = tail
                .split_once(expected)
                .unwrap_or_else(|| panic!("missing {expected:?} from {cmd}: {text}"))
                .1;
        }
        assert!(!text.contains("Unexpected"));
    }
}

#[test]
#[ignore = "needs cached Tectonic"]
fn recursion_limit_is_a_hard_error_and_static_mode_remains_opt_in() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fs::write(
        d.join("main.tex"),
        r"\documentclass{article}
\def\bad#1{\ifnum#1>0 \bad{#1}\fi}
\begin{document}No output.\bad{1}\end{document}",
    )
    .unwrap();
    blocked(d, &["--allow-engine"], "first runtime probe");
    fs::write(
        d.join("main.tex"),
        r"\documentclass{article}\begin{document}Example\end{document}",
    )
    .unwrap();
    blocked(d, &["--allow-engine"], "no runtime conditions");
    blocked(d, &["--allow-static"], "--allow-engine");
    let result = run(d, &["--allow-engine", "--allow-static"]);
    assert!(result.status.success(), "{result:?}");
    let r: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(r["original_pdf_sha256"], r["pdf_sha256"]);
    assert_eq!(r["decisions"], serde_json::json!([]));
}

#[test]
#[ignore = "needs cached Tectonic and Pandoc"]
fn named_hooks_once_only_and_explicitly_protected_definitions() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fs::write(
        d.join("main.tex"),
        r"\documentclass{article}
\newcommand{\pagelabel}{\ifodd\value{page}{}First\else Second\fi}
\edef\delayedlabel{\noexpand\pagelabel}
\xdef\anotherlabel{\unexpanded{\pagelabel}}
\NewHook{reading}
\AddToHook{reading}{\delayedlabel{} reading.}
\AddToHookNext{reading}{ Only once.}
\AtBeginDocument{\AtEndDocument{\par\anotherlabel{} page ends.}}
\begin{document}
\UseHook{reading}
\newpage
\UseHook{reading}
\end{document}",
    )
    .unwrap();
    let result = run(d, &["--allow-engine", "--word"]);
    assert!(result.status.success(), "{result:?}");
    let r: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(r["delayed_actions"]["UseHook"], 2);
    for hook in ["noexpand", "unexpanded", "begindocument", "enddocument"] {
        assert_eq!(r["delayed_actions"][hook], 1);
    }
    let o = Command::new("pandoc")
        .current_dir(d)
        .args(["-t", "plain", "out/main.docx"])
        .output()
        .unwrap();
    let text = String::from_utf8(o.stdout)
        .unwrap()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for expected in [
        "First reading.",
        "Only once.",
        "Second reading.",
        "Second page ends.",
    ] {
        assert_eq!(text.matches(expected).count(), 1, "{text}");
    }
}

#[test]
#[ignore = "needs cached Tectonic"]
fn recursion_can_stop_on_a_live_tex_counter() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fs::write(
        d.join("main.tex"),
        r"\documentclass{article}
\newcounter{remaining}
\setcounter{remaining}{3}
\def\tick{\ifnum\value{remaining}>0 Tick. \addtocounter{remaining}{-1}\tick\else Done.\fi}
\begin{document}\tick\end{document}",
    )
    .unwrap();
    let result = run(d, &["--allow-engine"]);
    assert!(result.status.success(), "{result:?}");
    let src = fs::read_to_string(d.join("out/main.tex")).unwrap();
    assert_eq!(src.matches("Tick.").count(), 3);
    assert_eq!(src.matches("Done.").count(), 1);
    assert!(!src.contains("QtRuntimeRecursionBoundary"));
}

#[test]
fn unapproved_path_components_and_unscheduled_package_code_stay_out_of_probes() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fs::write(d.join("private.tex"), "not granted").unwrap();
    for (source, reason) in [
        (r"\def\name{private}\input{\name}", "--include"),
        (
            r"\newcommand{\partfile}[1]{\input{#1}}\partfile{private.tex}",
            "--include",
        ),
        (r"\def\base{..}\input{\base/private}", "unsafe path"),
        (
            r"\def\file{private}\let\file\other\input{\file}",
            "ambiguous",
        ),
        (r"\def\base{/tmp}\input{\base/private}", "unsafe path"),
        (
            r"\def\base{https://example.com}\addbibresource{\base/sample.bib}",
            "unsafe path",
        ),
        (
            r"\def\base{private}\def\base{other}\input{\base}",
            "ambiguous path",
        ),
        (r"\def\file{\file}\input{\file}", "cyclic"),
        (r"\input{\file}\def\file{private}", "unknown"),
        (r"\iftrue\def\file{private}\fi\input{\file}", "ambiguous"),
        (
            r"\def\ext{tex}\IfFileExists{private.\ext}{Yes}{No}",
            "--include",
        ),
        (r"\input{section\arabic{page}}", "counter"),
        (r"\def\lib{private}\usepackage{\lib}", "unsafe path"),
        (r"\NewDocumentCommand{\readout}{d<>}{#1}", "xparse"),
    ] {
        fs::write(d.join("main.tex"), source).unwrap();
        blocked(d, &["--allow-engine"], reason);
    }
    fs::write(d.join("main.tex"), r"\usepackage{reading}").unwrap();
    for (body, msg) in [
        (r"\iffalse\write18{never}\fi\endinput", "unsupported I/O"),
        (r"\endinput\def\hidden{not final}", "unsupported runtime"),
        (
            r"\AtBeginDocument{\input{../escape}}\endinput",
            "unsafe path",
        ),
    ] {
        fs::write(d.join("reading.sty"), body).unwrap();
        blocked(d, &["--allow-engine", "--include", "reading.sty"], msg);
    }
}

fn check_exports(d: &Path, expected: &[&str]) {
    for (bin, args) in [
        ("pdftotext", &["out/main.pdf", "-"][..]),
        ("pandoc", &["-t", "plain", "out/main.docx"][..]),
    ] {
        let output = Command::new(bin)
            .args(args)
            .current_dir(d)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let text = String::from_utf8(output.stdout)
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let mut tail = text.as_str();
        for phrase in expected {
            tail = tail
                .split_once(phrase)
                .unwrap_or_else(|| panic!("{bin} omitted {phrase} from {text}"))
                .1;
        }
    }
}

#[test]
#[ignore = "needs cached Tectonic, etoolbox, xparse, xstring, Pandoc and pdftotext"]
fn class_style_paths_and_package_decisions_are_exported_together() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fs::create_dir(d.join("chapters")).unwrap();
    let inputs = [
        ("main.tex", include_str!("../examples/runtime-tex/deep.tex")),
        (
            "qtrules.sty",
            include_str!("../examples/runtime-tex/qtrules.sty"),
        ),
        (
            "qtreading.cls",
            include_str!("../examples/runtime-tex/qtreading.cls"),
        ),
        (
            "chapters/observations.tex",
            include_str!("../examples/runtime-tex/chapters/observations.tex"),
        ),
    ];
    for (file, src) in inputs {
        fs::write(d.join(file), src).unwrap();
    }
    let result = run(
        d,
        &[
            "--allow-engine",
            "--include",
            "chapters/observations.tex",
            "--include",
            "qtrules.sty",
            "--include",
            "qtreading.cls",
            "--word",
        ],
    );
    assert!(result.status.success(), "{result:?}");
    let r: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(r["original_pdf_sha256"], r["pdf_sha256"]);
    assert_eq!(r["macro_calls"]["countsteps"], 161);
    assert_eq!(r["delayed_actions"]["begindocument"], 1);
    assert_eq!(r["package_commands"]["rating"], "newrobustcmd");
    assert_eq!(r["package_commands"]["reading"], "NewDocumentCommand");
    assert_eq!(
        r["dynamic_paths"]["main.tex"],
        serde_json::json!(["chapters/observations.tex", "chapters/observations.tex"])
    );
    for (file, src) in inputs {
        assert_eq!(fs::read_to_string(d.join(file)).unwrap(), src);
        let frozen = fs::read_to_string(d.join("out").join(file)).unwrap();
        for absent in [
            "QtRuntime",
            "Missing",
            "mismatch",
            "\\ifnum",
            "\\IfFileExists",
            "\\ifboolexpr",
        ] {
            assert!(!frozen.contains(absent), "{frozen}");
        }
    }
    check_exports(
        d,
        &[
            "A reproducible reading",
            "After 160 steps: Zero reached.",
            "Rules loaded.",
            "Sample is in the lower band.",
            "Control is in the upper band.",
            "Flagged reading 1.",
            "Ordinary reading 2.",
            "Anonymous reviewer 1.",
            "External reviewer 2.",
            "Prefix check passed.",
            "Width check passed.",
        ],
    );
}

#[test]
#[ignore = "needs cached Tectonic, Pandoc and pdftotext"]
fn depth_limit_with_live_and_decreasing_guards_is_inclusive() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let src = r"\documentclass{article}
\def\rdown#1{\ifnum#1>0 \rdown{\number\numexpr#1-1\relax}\else Reached zero.\fi}
\newcounter{remaining}
\setcounter{remaining}{511}
\def\tick{\ifnum\value{remaining}>0 \addtocounter{remaining}{-1}\tick\else Counter complete.\fi}
\begin{document}\rdown{511} \tick\end{document}";
    fs::write(
        d.join("main.tex"),
        src.replace(r"\rdown{511}", r"\rdown{512}"),
    )
    .unwrap();
    blocked(d, &["--allow-engine"], "first runtime probe");
    fs::write(d.join("main.tex"), src).unwrap();
    let result = run(d, &["--allow-engine", "--word"]);
    assert!(result.status.success(), "{result:?}");
    let r: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(r["recursion_limit"], 512);
    for name in ["tick", "rdown"] {
        assert_eq!(r["macro_calls"][name], 512);
    }
    assert_eq!(r["decisions"].as_array().unwrap().len(), 1024);
    assert_eq!(r["original_pdf_sha256"], r["pdf_sha256"]);
    check_exports(d, &["Reached zero. Counter complete."]);
}

#[test]
#[ignore = "needs cached Tectonic, Pandoc and pdftotext"]
fn dynamic_inputs_change_later_bindings_and_counter_paths_follow_source_order() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    fs::write(
        d.join("main.tex"),
        r"\documentclass{article}
\def\settings{setup}
\input{\settings}
\newcounter{sample}
\begin{document}
\setcounter{sample}{1}
\input{\prefix\arabic{sample}}
\stepcounter{sample}
\input{\prefix\number\value{sample}.tex}
\end{document}",
    )
    .unwrap();
    fs::write(
        d.join("setup.tex"),
        r"\def\prefix{dyn}\expandafter\def\csname reading1\endcsname{First reading.}",
    )
    .unwrap();
    fs::write(d.join("dyn1.tex"), r"\csname reading1\endcsname").unwrap();
    fs::write(
        d.join("dyn2.tex"),
        r"\ifnum\value{sample}=2 Second reading.\else Unexpected.\fi",
    )
    .unwrap();
    let result = run(
        d,
        &[
            "--allow-engine",
            "--word",
            "--include",
            "dyn1.tex",
            "--include",
            "dyn2.tex",
            "--include",
            "setup.tex",
        ],
    );
    assert!(result.status.success(), "{result:?}");
    let r: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        r["dynamic_paths"]["main.tex"],
        serde_json::json!(["setup", "dyn1", "dyn2.tex"])
    );
    assert_eq!(r["original_pdf_sha256"], r["pdf_sha256"]);
    check_exports(d, &["First reading.", "Second reading."]);
}
