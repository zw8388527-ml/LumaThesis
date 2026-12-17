//! Evidence contracts bind review statements to an exact manuscript revision.
use crate::{config, load, save, save_json, sha};
use anyhow::{Context, Result, ensure};
use regex::Regex;
use serde_json::{Value as V, json};
use std::{
    collections::{BTreeMap, BTreeSet as Set},
    path::{Path, PathBuf},
};

#[derive(clap::Subcommand)]
pub enum Command {
    Plan {
        output_dir: PathBuf,
        #[arg(long)]
        manuscript: PathBuf,
    },
    Validate {
        contract: PathBuf,
        #[arg(long)]
        manuscript: Option<PathBuf>,
        #[arg(long)]
        markdown: bool,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        write: bool,
    },
    Calibrate {
        ai_review: PathBuf,
        human_review: PathBuf,
        #[arg(long, default_value_t = 0.45)]
        threshold: f64,
        #[arg(long)]
        output: PathBuf,
    },
    Aggregate {
        #[arg(required = true)]
        deltas: Vec<PathBuf>,
        #[arg(long, default_value_t = 2)]
        min_support: usize,
        #[arg(long)]
        output: PathBuf,
    },
}
fn s(v: &V) -> &str {
    v.as_str().unwrap_or_default().trim()
}
fn list(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
const CORE: [&str; 3] = ["methods", "contribution", "clarity"];
pub(crate) fn plan(dir: &Path, ms: &Path) -> Result<V> {
    let cfg = config(dir)?;
    let strict = cfg["review_policy"] == "strict";
    let scope = match s(&cfg["literature_scope"]) {
        "" | "auto" => {
            if cfg["reference_mode"] == "specified_paths" {
                "closed_corpus"
            } else {
                "open_literature"
            }
        }
        x => x,
    };
    let mut budget = if strict {
        json!({"max_input_tokens":90000,"max_output_tokens":30000,"max_wall_seconds":3600,"max_search_queries":20,"max_pdf_annotations":30})
    } else {
        json!({"max_input_tokens":30000,"max_output_tokens":10000,"max_wall_seconds":1200,"max_search_queries":8,"max_pdf_annotations":12})
    };
    for (key, v) in budget.as_object_mut().unwrap() {
        let n = &cfg["review_budget"][key];
        if n.as_f64().is_some_and(|x| x >= 0.) {
            *v = n.clone();
        }
    }
    let reg = dir.join("reviewer_persona_registry.json");
    let roles = if reg.exists() {
        load(&reg)?
    } else {
        serde_json::from_str(include_str!(
            "../skills/paper-spine/references/reviewer-persona-registry.json"
        ))?
    };
    ensure!(
        !list(&roles["personas"]).is_empty(),
        "empty reviewer registry"
    );
    let special = cfg["special_requirements"].to_string().to_lowercase();
    let has = |xs: &[&str]| xs.iter().any(|x| special.contains(x));
    let (selected, conditional): (Vec<_>, Vec<_>) =
        list(&roles["personas"]).iter().partition(|r| {
            let role = s(&r["role"]);
            role == "editor"
                || strict && CORE.contains(&role)
                || match s(&r["activation"]) {
                    "open_literature" => scope == "open_literature",
                    "historical_context" => has(&[
                        "history",
                        "historical",
                        "trajectory",
                        "lineage",
                        "脉络",
                        "历史",
                        "演进",
                    ]),
                    "baseline_trigger" => has(&[
                        "baseline",
                        "benchmark",
                        "dataset gap",
                        "closest work",
                        "基线",
                        "数据集",
                        "最近工作",
                    ]),
                    "claim_trigger" => has(&[
                        "first",
                        "best",
                        "state-of-the-art",
                        "general",
                        "novel",
                        "首次",
                        "最佳",
                        "普适",
                        "新颖",
                    ]),
                    _ => false,
                }
        });
    Ok(
        json!({"schema_version":"1.0","policy":if strict{"strict"}else{"balanced"},"literature_scope":scope,"selected_personas":selected,"conditional_personas":conditional,"budget_ceiling":budget,"manuscript":{"path":ms,"sha256":sha(ms)?},"stop_rules":["Stop when the coverage question is answered or the budget is reached.","Record service failures separately from empty results.","Preserve grounded high-severity findings."]}),
    )
}
pub fn validate(c: &V, ms: Option<&Path>) -> Result<V> {
    let mut errors = Vec::<String>::new();
    let mut warnings = Vec::<String>::new();
    macro_rules! check {($cond:expr,$($arg:tt)*)=>{if !$cond {errors.push(format!($($arg)*))}}}
    check!(c["schema_version"] == "1.0", "schema_version must be 1.0");
    check!(!s(&c["review_id"]).is_empty(), "missing review_id");
    check!(
        matches!(s(&c["policy"]), "balanced" | "strict"),
        "invalid policy"
    );
    check!(
        matches!(
            s(&c["literature_scope"]),
            "open_literature" | "closed_corpus"
        ),
        "invalid literature_scope"
    );
    let strict = c["policy"] == "strict";
    let hash = s(&c["manuscript"]["sha256"]);
    check!(
        hash.len() == 64
            && hash
                .bytes()
                .all(|x| x.is_ascii_digit() || matches!(x, b'a'..=b'f')),
        "invalid manuscript.sha256"
    );
    check!(
        !s(&c["manuscript"]["path"]).is_empty(),
        "missing manuscript.path"
    );
    if let Some(file) = ms {
        check!(
            sha(file)? == hash,
            "manuscript.sha256 does not match supplied file"
        );
    } else {
        warnings.push("No manuscript supplied for independent hash verification.".into())
    }
    let mut ids = Set::new();
    let mut reviewers = Set::new();
    let mut roles = Set::new();
    let mut findings = Set::new();
    let mut blockers = Set::new();
    let (mut input, mut output, mut wall, mut unavailable) = (0u64, 0u64, 0f64, 0);
    check!(
        c["tool_receipts"].is_array(),
        "tool_receipts must be a list"
    );
    for t in list(&c["tool_receipts"]) {
        let id = s(&t["receipt_id"]);
        let status = s(&t["status"]);
        let action = s(&t["action"]);
        check!(
            !id.is_empty() && ids.insert(id),
            "duplicate or missing receipt_id {id}"
        );
        check!(
            !action.is_empty()
                && matches!(
                    status,
                    "completed" | "partial" | "no_hit" | "provider_failure" | "not_started"
                ),
            "{id}: invalid action/status"
        );
        if action == "paper_search" {
            check!(
                !s(&t["query"]).is_empty() && !s(&t["provider"]).is_empty(),
                "{id}: missing query/provider"
            );
            check!(
                status != "no_hit" || t["result_count"] == 0,
                "{id}: no_hit requires result_count=0"
            );
            check!(
                status != "provider_failure" || !s(&t["error"]).is_empty(),
                "{id}: missing provider error"
            );
        }
        if matches!(action, "pdf_locate" | "pdf_annotate" | "manuscript_read") {
            check!(
                !s(&t["target_locator"]).is_empty(),
                "{id}: missing target_locator"
            );
        }
        let u = &t["usage"];
        check!(
            u.is_null() || u.is_object(),
            "{id}: usage must be an object"
        );
        if u["telemetry_status"] == "unavailable" {
            unavailable += 1;
            warnings.push(format!(
                "{id}: telemetry unavailable, zero is not measured cost"
            ));
        } else {
            check!(
                u["telemetry_status"].is_null() || u["telemetry_status"] == "measured",
                "{id}: invalid telemetry_status"
            );
        }
        for (key, sum) in [("input_tokens", &mut input), ("output_tokens", &mut output)] {
            if let Some(v) = u.get(key) {
                if let Some(n) = v.as_u64().and_then(|n| sum.checked_add(n)) {
                    *sum = n;
                } else {
                    errors.push(format!("{id}: invalid {key}"));
                }
            }
        }
        if let Some(v) = u.get("wall_seconds") {
            if let Some(n) = v.as_f64().filter(|n| *n >= 0.0) {
                wall += n;
            } else {
                errors.push(format!("{id}: invalid wall_seconds"));
            }
        }
    }
    for r in list(&c["reviewers"]) {
        let id = s(&r["reviewer_id"]);
        let role = s(&r["role"]);
        check!(
            !id.is_empty() && reviewers.insert(id),
            "invalid or duplicate reviewer_id {id}"
        );
        check!(
            !role.is_empty() && !s(&r["persona_id"]).is_empty(),
            "{id}: need persona_id and role"
        );
        roles.insert(role);
        check!(
            ids.contains(s(&r["receipt_id"])),
            "{id}: unresolved receipt"
        );
        check!(
            !strict || r["independent_pass"] == true,
            "{id}: independent_pass needed"
        );
    }
    check!(!reviewers.is_empty(), "at least one reviewer is required");
    if strict {
        for role in CORE {
            check!(roles.contains(role), "missing independent role {role}");
        }
    }
    let loc = Regex::new(
        r"(?i)(?:\b(?:page|p\.|lines?|paragraph|fig(?:ure)?\.?|table|eq(?:uation)?\.?)\s*[a-z]?\d+|\b(?:appendix|supp(?:lement)?\.?)\s*[a-z0-9]+|[页行段图表]\s*\d+|附录\s*[a-z0-9一二三四五六七八九十]+)",
    )?;
    let (mut grounded, mut external) = (0, 0);
    check!(c["findings"].is_array(), "findings must be a list");
    for f in list(&c["findings"]) {
        let id = s(&f["finding_id"]);
        check!(
            !id.is_empty() && findings.insert(id),
            "missing or duplicate finding_id {id}"
        );
        check!(
            reviewers.contains(s(&f["reviewer_id"])),
            "{id}: unknown reviewer"
        );
        for k in ["criterion", "summary", "recommendation"] {
            check!(!s(&f[k]).is_empty(), "{id}: missing {k}");
        }
        check!(
            f["confidence"]
                .as_f64()
                .is_some_and(|n| (0.0..=1.0).contains(&n)),
            "{id}: invalid confidence"
        );
        let sev = s(&f["severity"]);
        let disp = s(&f["disposition"]);
        let high = matches!(sev, "CRITICAL" | "MAJOR");
        check!(
            high || matches!(sev, "MINOR" | "OBSERVATION"),
            "{id}: invalid severity"
        );
        check!(
            matches!(
                disp,
                "open" | "resolved" | "advisory" | "dismissed" | "needs_author"
            ),
            "{id}: invalid disposition"
        );
        if high && matches!(disp, "open" | "needs_author") {
            blockers.insert(id);
        }
        let before = errors.len();
        check!(
            !list(&f["paper_evidence"]).is_empty(),
            "{id}: missing paper_evidence"
        );
        for a in list(&f["paper_evidence"]) {
            check!(
                loc.is_match(s(&a["locator"])),
                "{id}: locator must include a manuscript coordinate"
            );
            check!(a["source_sha256"] == hash, "{id}: source_sha256 mismatch");
            if a["kind"] == "absence_scan" {
                check!(
                    !s(&a["search_scope"]).is_empty()
                        && !list(&a["search_terms"]).is_empty()
                        && ids.contains(s(&a["receipt_id"])),
                    "{id}: incomplete absence_scan"
                );
            } else {
                check!(
                    matches!(s(&a["kind"]), "quote" | "figure" | "table" | "equation")
                        && !s(&a["quote"]).is_empty(),
                    "{id}: invalid anchor or missing quote"
                );
            }
        }
        if before == errors.len() {
            grounded += 1;
        }
        let trace = list(&f["tool_receipt_ids"]);
        check!(
            !trace.is_empty() && trace.iter().all(|x| ids.contains(s(x))),
            "{id}: missing or unresolved tool_receipt_ids"
        );
        check!(
            f.get("external_evidence").is_none_or(V::is_array),
            "{id}: external_evidence must be an array"
        );
        let mut retrieved = false;
        for a in list(&f["external_evidence"]) {
            check!(
                !s(&a["provider"]).is_empty() && !s(&a["query"]).is_empty(),
                "{id}: missing query/provider"
            );
            match s(&a["status"]) {
                "retrieved" | "verified" => {
                    let ok = !s(&a["record_id"]).is_empty() || !s(&a["url"]).is_empty();
                    check!(ok, "{id}: need record_id or URL");
                    retrieved |= ok;
                }
                "provider_failure" => {
                    check!(!s(&a["error"]).is_empty(), "{id}: missing provider error");
                }
                "partial" | "no_hit" | "not_started" => (),
                _ => errors.push(format!("{id}: invalid external evidence status")),
            }
        }
        if retrieved {
            external += 1;
        } else if c["literature_scope"] == "open_literature"
            && matches!(
                s(&f["criterion"]).to_lowercase().as_str(),
                "novelty" | "baseline" | "positioning" | "historical_context" | "citation_coverage"
            )
        {
            check!(
                !high && disp == "advisory",
                "{id}: cannot hard-block without retrieved external evidence, use advisory"
            );
        }
    }
    let syn = &c["synthesis"];
    let b = list(&syn["blocker_finding_ids"]);
    check!(
        syn.get("blocker_finding_ids").is_none_or(V::is_array)
            && b.iter().all(|x| findings.contains(s(x))),
        "invalid blocker_finding_ids"
    );
    match s(&syn["status"]) {
        "PASS" => {
            check!(
                blockers.is_empty() && b.is_empty(),
                "PASS contradicts blockers {blockers:?}"
            );
        }
        "BLOCKED" => {
            check!(
                !b.is_empty() && blockers.iter().all(|x| b.iter().any(|v| s(v) == *x)),
                "identify unresolved blockers"
            );
        }
        _ => errors.push("synthesis.status must be PASS or BLOCKED".into()),
    }
    Ok(
        json!({"ok":errors.is_empty(),"errors":errors,"warnings":warnings,"finding_count":list(&c["findings"]).len(),"grounded_finding_count":grounded,"external_grounded_count":external,"tool_receipt_count":ids.len(),"input_tokens":input,"output_tokens":output,"wall_seconds":wall,"telemetry_unavailable_count":unavailable,"synthesis":syn["status"]}),
    )
}
fn ratio(a: usize, b: usize) -> f64 {
    (1000.0 * a as f64 / b.max(1) as f64).round() / 1000.0
}
fn calibrate(ai: V, human: V, threshold: f64) -> Result<V> {
    ensure!((0.0..=1.0).contains(&threshold), "invalid threshold");
    let aa = ai["findings"].as_array().context("expected AI findings")?;
    let hh = human["findings"]
        .as_array()
        .context("expected human findings")?;
    let word = Regex::new(r"[a-z0-9]+|[一-鿿]")?;
    let tokens = |x: &V| {
        word.find_iter(
            &format!(
                "{} {} {}",
                s(&x["criterion"]),
                s(&x["summary"]),
                s(&x["recommendation"])
            )
            .to_lowercase(),
        )
        .map(|m| m.as_str().to_owned())
        .collect::<Set<_>>()
    };
    let indexed = aa.iter().map(|a| (a, tokens(a))).collect::<Vec<_>>();
    let (mut used, mut alignment, mut misses, mut suggestions) =
        (Set::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut total, mut caught) = (0, 0);
    for h in hh {
        let w = match s(&h["severity"]) {
            "CRITICAL" => 4,
            "MAJOR" => 3,
            "MINOR" => 2,
            _ => 1,
        };
        total += w;
        let words = tokens(h);
        let (mut best, mut score, mut explicit) = ("", 0f64, false);
        for (a, other) in &indexed {
            let id = s(&a["finding_id"]);
            if id.is_empty() || used.contains(id) {
                continue;
            }
            if list(&h["matching_ai_ids"]).iter().any(|x| s(x) == id) {
                best = id;
                score = 1.;
                explicit = true;
                break;
            }
            if other.is_empty() || words.is_empty() {
                continue;
            }
            let candidate = (words.intersection(other).count() as f64
                / words.union(other).count() as f64
                + if a["criterion"] == h["criterion"] {
                    0.1
                } else {
                    0.
                })
            .min(1.);
            if candidate > score {
                score = candidate;
                best = id;
            }
        }
        let hit = !best.is_empty() && score >= threshold;
        alignment.push(json!({"human_finding_id":h["finding_id"],"ai_finding_id":hit.then_some(best),"score":(score*1000.).round()/1000.,"method":if explicit{"explicit"}else{"lexical"},"requires_human_confirmation":!explicit,"verdict":if hit{"hit"}else{"miss"}}));
        if hit {
            used.insert(best);
            caught += w;
            continue;
        }
        let role = h.get("expected_persona").unwrap_or(&h["reviewer_role"]);
        let picked = !role.is_null()
            && list(&ai["reviewers"])
                .iter()
                .any(|r| r["persona_id"] == *role);
        misses.push(json!({"human_finding_id":h["finding_id"],"criterion":h["criterion"],"expected_persona":role,"severity":h["severity"],"failure_mode":if picked{"prompt_failure"}else if role.is_null(){"uncategorized"}else{"selection_failure"}}));
        suggestions.push(json!({"type":if picked{"strengthen_persona_prompt"}else{"selection_policy_adjustment"},"target_persona":role,"criterion":h["criterion"],"support":1,"evidence_finding_ids":[h["finding_id"]]}));
    }
    let extras = aa
        .iter()
        .map(|a| s(&a["finding_id"]))
        .filter(|id| !used.contains(id))
        .collect::<Vec<_>>();
    let stats=list(&ai["reviewers"]).iter().map(|r|{
        let rows=aa.iter().filter(|a|a["reviewer_id"]==r["reviewer_id"]).collect::<Vec<_>>();
        let noise=rows.iter().filter(|a|!used.contains(s(&a["finding_id"]))).count();
        json!({"reviewer_id":r["reviewer_id"],"persona_id":r["persona_id"],"comments_emitted":rows.len(),"human_issues_helped_catch":rows.len()-noise,"false_alarms":noise,"noise_ratio":(!rows.is_empty()).then(||ratio(noise,rows.len()))})
    }).collect::<Vec<_>>();
    let n = used.len();
    Ok(
        json!({"schema_version":"1.0","paper_id":ai.get("review_id").unwrap_or(&human["review_id"]),"alignment_threshold":threshold,"alignment_requires_human_confirmation":alignment.iter().any(|a|a["requires_human_confirmation"]==true),"metrics":{"n_hits":n,"n_ai":aa.len(),"n_human":hh.len(),"n_misses":misses.len(),"n_false_alarms":extras.len(),"precision":ratio(n,aa.len()),"recall":ratio(n,hh.len()),"f1":ratio(n*2,aa.len()+hh.len()),"severity_weighted_recall":ratio(caught,total)},"alignments":alignment,"persona_stats":stats,"suggestions":suggestions,"miss_attributions":misses,"false_alarm_finding_ids":extras,"automatic_registry_mutation":false}),
    )
}
fn aggregate(deltas: Vec<V>, min: usize) -> Result<V> {
    let mut groups = BTreeMap::new();
    for d in &deltas {
        let id = d["paper_id"].as_str().context("missing paper_id")?;
        for item in list(&d["suggestions"]) {
            let key = (
                s(&item["type"]),
                item["target_persona"].as_str(),
                item["criterion"].as_str(),
            );
            groups.entry(key).or_insert_with(Set::new).insert(id);
        }
    }
    let mut groups=groups.into_iter().filter(|(_,ids)|ids.len()>=min).map(|((action,target,criterion),ids)|json!({"type":action,"target_persona":target,"criterion":criterion,"supporting_papers":ids,"support":ids.len()})).collect::<Vec<_>>();
    groups.sort_by_key(|g| std::cmp::Reverse(g["support"].as_u64()));
    Ok(
        json!({"schema_version":"1.0","min_support":min,"recommendations":groups,"automatic_registry_mutation":false}),
    )
}
impl Command {
    pub fn run(self) -> Result<bool> {
        let (path, v) = match self {
            Self::Plan {
                output_dir,
                manuscript,
            } => (
                output_dir.join("review_prompts/review_plan.json"),
                plan(&output_dir, &manuscript)?,
            ),
            Self::Validate {
                contract,
                manuscript,
                markdown,
                json,
                write,
            } => {
                let mut v = validate(&load(&contract)?, manuscript.as_deref())?;
                v["contract_path"] = json!(contract);
                let ok = v["ok"] == true;
                let mut md = format!(
                    "# Evidence review check\n\nContract {}. Synthesis {}.\n",
                    if ok { "PASS" } else { "FAIL" },
                    s(&v["synthesis"])
                );
                for key in ["errors", "warnings"] {
                    for e in list(&v[key]) {
                        md.push_str(&format!("- {}\n", s(e)));
                    }
                }
                if write {
                    save(&contract.with_file_name("evidence_review_check.md"), &md)?;
                }
                if json || write && !markdown {
                    println!("{}", serde_json::to_string_pretty(&v)?)
                } else {
                    print!("{md}")
                }
                return Ok(ok);
            }
            Self::Calibrate {
                ai_review,
                human_review,
                threshold,
                output,
            } => (
                output,
                calibrate(load(&ai_review)?, load(&human_review)?, threshold)?,
            ),
            Self::Aggregate {
                deltas,
                min_support,
                output,
            } => (
                output,
                aggregate(
                    deltas.iter().map(|p| load(p)).collect::<Result<_>>()?,
                    min_support.max(1),
                )?,
            ),
        };
        save_json(&path, &v)?;
        println!("{}", path.display());
        Ok(true)
    }
}
