use super::*;

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Venue {
    #[value(alias = "research-notes-of-the-aas")]
    Rnaas,
    #[value(alias = "bg")]
    Biogeosciences,
    #[value(alias = "journal-of-statistical-software")]
    Jss,
    PlosMedicine,
    #[value(alias = "conphys")]
    ConservationPhysiology,
    #[value(alias = "physical-review-letters")]
    Prl,
    #[value(alias = "physical-review-b")]
    Prb,
    #[value(alias = "astronomy-and-astrophysics")]
    Aanda,
    JamiaOpen,
    #[value(alias = "journal-of-open-source-software")]
    Joss,
    PlosOne,
    PlosComputationalBiology,
    ScientificReports,
    IeeeAccess,
    Jmlr,
    Bioinformatics,
    Pnas,
    #[value(alias = "geophysical-research-letters")]
    Grl,
    #[value(alias = "astrophysical-journal-letters")]
    Apjl,
    #[value(alias = "nar")]
    NucleicAcidsResearch,
    #[value(alias = "ncomms")]
    NatureCommunications,
}
impl Venue {
    pub(super) fn source(self) -> &'static str {
        match self {
            Self::Rnaas => include_str!("../../examples/venues/rnaas.json"),
            Self::Biogeosciences => include_str!("../../examples/venues/biogeosciences.json"),
            Self::Jss => include_str!("../../examples/venues/jss.json"),
            Self::PlosMedicine => include_str!("../../examples/venues/plos-medicine.json"),
            Self::ConservationPhysiology => {
                include_str!("../../examples/venues/conservation-physiology.json")
            }
            Self::Prl => include_str!("../../examples/venues/prl.json"),
            Self::Prb => include_str!("../../examples/venues/prb.json"),
            Self::Aanda => include_str!("../../examples/venues/aanda.json"),
            Self::JamiaOpen => include_str!("../../examples/venues/jamia-open.json"),
            Self::Joss => include_str!("../../examples/venues/joss.json"),
            Self::IeeeAccess => include_str!("../../examples/venues/ieee-access.json"),
            Self::Jmlr => include_str!("../../examples/venues/jmlr.json"),
            Self::Bioinformatics => include_str!("../../examples/venues/bioinformatics.json"),
            Self::Pnas => include_str!("../../examples/venues/pnas.json"),
            Self::Grl => include_str!("../../examples/venues/grl.json"),
            Self::Apjl => include_str!("../../examples/venues/apjl.json"),
            Self::NucleicAcidsResearch => {
                include_str!("../../examples/venues/nucleic-acids-research.json")
            }
            Self::NatureCommunications => {
                include_str!("../../examples/venues/nature-communications.json")
            }
            Self::PlosOne => include_str!("../../examples/venues/plos-one.json"),
            Self::PlosComputationalBiology => {
                include_str!("../../examples/venues/plos-computational-biology.json")
            }
            Self::ScientificReports => {
                include_str!("../../examples/venues/scientific-reports.json")
            }
        }
    }
}

pub(super) const PARTS: [&str; 5] = [
    "front_matter",
    "introduction",
    "methods_or_approach",
    "results_or_analysis",
    "discussion_and_conclusion",
];
pub(super) const AREAS: [&str; 9] = [
    "title",
    "abstract",
    "body",
    "figures",
    "tables",
    "references",
    "attachments",
    "required_sections",
    "required_materials",
];
type Ids<'a> = BTreeSet<&'a str>;
fn date(s: &str) -> bool {
    s.len() == 10 && chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
}
fn cite(a: &mut Audit, value: &Value, label: &str, sources: &Ids, official: Option<&Ids>) {
    let refs = strings(&value["source_ids"]);
    a.require(
        !refs.is_empty(),
        format!("{label} must cite at least one source_id."),
    );
    for id in &refs {
        a.require(
            sources.contains(id),
            format!("{label} references unknown source_ids: {id}"),
        );
    }
    if let Some(known) = official {
        a.require(
            refs.iter().any(|id| known.contains(id)),
            format!("{label} must cite an official source."),
        );
    }
}
fn identifier<'a>(a: &mut Audit, v: &'a Value, label: &str, ids: &mut Ids<'a>) {
    let id = text(v, "id");
    a.require(!id.is_empty(), format!("{label}.id is required."));
    a.require(ids.insert(id), format!("Duplicate {label} id: {id}"));
}
pub(crate) fn validate_profile(path: &Path, p: &Value, digest: &str) -> Audit {
    let mut a = Audit::new("target_profile", path);
    a.require(p["schema_version"] == "1.0", "schema_version must be 1.0.");
    a.required(&p["target"], "target", &["name", "article_type"]);
    a.require(
        date(text(&p["target"], "researched_at")),
        "target.researched_at must be an ISO date (YYYY-MM-DD).",
    );
    let mut ids = Ids::new();
    let mut official = Ids::new();
    for (i, s) in list(&p["sources"]).iter().enumerate() {
        let label = format!("sources[{}]", i + 1);
        identifier(&mut a, s, "source", &mut ids);
        let authority = text(s, "authority");
        a.require(
            matches!(
                authority,
                "official" | "published_corpus" | "user_supplied" | "inferred"
            ),
            format!("{label}.authority is invalid."),
        );
        if authority == "official" {
            official.insert(text(s, "id"));
        }
        let url = text(s, "url");
        a.require(
            url.split_once("://").is_some_and(|(scheme, rest)| {
                matches!(scheme, "http" | "https")
                    && !rest.is_empty()
                    && !rest.starts_with('/')
                    && !rest.chars().any(char::is_whitespace)
            }),
            format!("{label}.url must be an HTTP(S) source URL."),
        );
        a.require(
            date(text(s, "checked_at")),
            format!("{label}.checked_at must be an ISO date."),
        );
    }
    a.require(
        !official.is_empty(),
        "At least one official source is required for a target profile.",
    );
    a.require(
        !strings(&p["format"]["manuscript_formats"]).is_empty(),
        "format.manuscript_formats must list at least one accepted format.",
    );
    cite(&mut a, &p["format"], "format", &ids, None);
    if let Some(parts) = p["five_part_preferences"].as_object() {
        for k in parts.keys().filter(|k| !PARTS.contains(&k.as_str())) {
            a.warnings.push(format!(
                "Ignoring non-canonical five-part preference key: {k}"
            ));
        }
    }
    for key in PARTS {
        let part = &p["five_part_preferences"][key];
        let label = format!("five_part_preferences.{key}");
        a.require(
            !strings(&part["preferred_moves"]).is_empty(),
            format!("{label}.preferred_moves must not be empty."),
        );
        for name in ["avoid", "evidence_expectations"] {
            a.require(
                part[name].is_array(),
                format!("{label}.{name} must be a list."),
            );
        }
        cite(&mut a, part, &label, &ids, None);
    }
    let mut requirements = Ids::new();
    for (i, r) in list(&p["package_requirements"]).iter().enumerate() {
        let label = format!("package_requirements[{}]", i + 1);
        identifier(&mut a, r, "package requirement", &mut requirements);
        let disposition = text(r, "disposition");
        let state = text(r, "condition_status");
        a.require(
            matches!(disposition, "required" | "conditional" | "optional"),
            format!("{label}.disposition is invalid."),
        );
        a.require(
            matches!(state, "applies" | "not_applicable" | "unresolved"),
            format!("{label}.condition_status is invalid."),
        );
        if disposition == "required" {
            a.require(
                state == "applies",
                format!("{label} is required and must have condition_status=applies."),
            );
        }
        if disposition == "conditional" && state == "unresolved" {
            a.warnings.push(format!(
                "{label} remains conditional-unresolved and will block bundle assembly."
            ));
        }
        let extensions = strings(&r["accepted_extensions"]);
        a.require(
            !extensions.is_empty() && extensions.iter().all(|e| e.starts_with('.') && e.len() > 1),
            format!("{label}.accepted_extensions must contain dotted extensions."),
        );
        a.require(
            matches!(
                text(r, "reuse_policy"),
                "reuse_if_identical" | "revalidate" | "regenerate" | "author_supply"
            ),
            format!("{label}.reuse_policy is invalid."),
        );
        cite(&mut a, r, &label, &ids, None);
    }
    a.require(
        !requirements.is_empty(),
        "package_requirements must contain at least one item.",
    );
    if let Some(stage) = p["target"].get("submission_stage") {
        a.require(
            stage == "initial" || stage == "revision",
            "Unknown submission_stage.",
        );
        a.require(
            !text(&p["target"], "profile_version").is_empty(),
            "Missing profile_version.",
        );
    }
    layout::profile(path, p, &mut a);
    compliance(&mut a, p, &ids, &official, &requirements);
    a.details = json!({"target":p["target"]["name"],"submission_stage":p["target"]["submission_stage"],"profile_version":p["target"]["profile_version"],"profile_sha256":digest,"source_count":ids.len(),
        "official_source_count":official.len(),"requirement_count":requirements.len(),
        "compliance_coverage_count":list(&p["compliance"]["coverage"]).len(),
        "compliance_rule_count":list(&p["compliance"]["rules"]).len(),"external_action_authorized":false});
    a
}
fn compliance(a: &mut Audit, p: &Value, sources: &Ids, official: &Ids, requirements: &Ids) {
    let c = &p["compliance"];
    a.require(
        c["coverage"].is_array() && c["rules"].is_array(),
        "compliance must be an object with coverage and rules arrays.",
    );
    let mut coverage = BTreeMap::new();
    for e in list(&c["coverage"]) {
        let area = text(e, "area");
        let state = text(e, "status");
        let label = format!("compliance.coverage[{area}]");
        a.require(
            AREAS.contains(&area),
            format!("Unknown coverage area: {area}"),
        );
        a.require(
            coverage.insert(area, state).is_none(),
            format!("Duplicate compliance coverage area: {area}"),
        );
        a.require(
            matches!(state, "known" | "not_applicable" | "pending"),
            format!("{label}.status is invalid."),
        );
        cite(a, e, &label, sources, Some(official));
        a.required(e, &label, &["source_locator"]);
        if state == "not_applicable" {
            a.required(e, &label, &["note"]);
        }
        if state == "pending" {
            a.findings.push(format!("Compliance coverage {area} is pending and blocks target readiness until the official rule is resolved."));
        }
    }
    let rules = list(&c["rules"]);
    let mut ids = Ids::new();
    for r in rules {
        identifier(a, r, "compliance rule", &mut ids);
        let label = format!("compliance.rules[{}]", text(r, "id"));
        let area = text(r, "area");
        a.require(
            AREAS.contains(&area) && coverage.get(area) == Some(&"known"),
            format!("{label} requires compliance.coverage[{area}].status=known."),
        );
        let verification = text(r, "verification");
        a.require(
            matches!(
                verification,
                "machine_verifiable" | "needs_author_confirmation" | "advisory"
            ),
            format!("{label}.verification is invalid."),
        );
        cite(
            a,
            r,
            &label,
            sources,
            (verification != "advisory").then_some(official),
        );
        a.required(r, &label, &["unit", "source_locator", "remediation"]);
        let metric = text(r, "metric");
        let scope = text(r, "scope");
        let limit = &r["limit"];
        let operator = text(r, "operator");
        match metric {
            "word_count"
            | "character_count"
            | "characters_with_spaces"
            | "page_count"
            | "count" => {
                a.require(
                    matches!(operator, "max" | "min")
                        || (metric == "count" && operator == "exact" && limit.is_u64()),
                    format!("{label} requires max or min, or exact for integer counts."),
                );
                a.require(
                    limit.as_f64().is_some_and(|n| n >= 0.),
                    format!("{label}.limit must be a non-negative number."),
                );
                let valid = match metric {
                    "count" => matches!(
                        scope,
                        "figures"
                            | "tables"
                            | "references"
                            | "attachments"
                            | "display_items"
                            | "keywords"
                            | "submission_keywords"
                            | "orcid_markers"
                            | "footnotes"
                            | "abstract_citations"
                            | "abstract_graphics"
                            | "abstract_headings"
                            | "abstract_urls"
                            | "abstract_paragraphs"
                            | "abstract_displays"
                            | "aanda_abstract"
                            | "aanda_keywords"
                            | "aanda_class"
                            | "aanda_correspondents"
                            | "aanda_author_orcids"
                            | "jss_class"
                            | "jss_addresses"
                            | "jss_plain_metadata"
                            | "jss_keywords"
                            | "invalid_labels"
                            | "section_depth"
                            | "short_summary_paragraphs"
                            | "short_summary_list_items"
                            | "joss_metadata"
                            | "key_points"
                            | "longest_key_point"
                            | "line_number_markers"
                            | "max_figure_panels"
                            | "embedded_graphics"
                    ),
                    "page_count" => scope == "rendered_manuscript",
                    _ => matches!(
                        scope,
                        "title"
                            | "short_title"
                            | "short_summary"
                            | "abstract"
                            | "author_summary"
                            | "significance_statement"
                            | "plain_language_summary"
                            | "lay_summary"
                            | "joss_summary"
                            | "methods"
                            | "body"
                            | "full_text"
                    ),
                };
                a.require(
                    valid,
                    format!("{label} invalid scope for metric={metric}: {scope}"),
                );
            }
            "required_sections" | "section_order" | "required_material" | "abstract_labels" => {
                if metric == "abstract_labels" {
                    a.require(
                        scope == "abstract" && area == "abstract",
                        format!("{label} must target the abstract."),
                    );
                }
                a.require(
                    operator == "required",
                    format!("{label} requires operator=required."),
                );
                let values = strings(limit);
                a.require(
                    !values.is_empty(),
                    format!("{label}.limit must list required values."),
                );
                if metric == "required_material" {
                    for id in values {
                        a.require(
                            requirements.contains(id),
                            format!("{label} references unknown package requirement ids: {id}"),
                        );
                    }
                }
            }
            "aps_word_equivalents" => a.require(
                operator == "max"
                    && scope == "aps_counts"
                    && area == "body"
                    && limit.as_u64().is_some_and(|n| n > 0)
                    && verification == "machine_verifiable",
                format!("{label} requires a positive integer maximum for aps_counts."),
            ),
            "rnaas_word_count" => a.require(
                operator == "max"
                    && scope == "rnaas_counts"
                    && area == "body"
                    && limit.as_u64().is_some_and(|n| n > 0)
                    && verification == "machine_verifiable",
                format!("{label} requires a positive integer maximum for rnaas_counts."),
            ),
            "agu_publication_units" => a.require(
                operator == "max"
                    && scope == "publication_counts"
                    && area == "body"
                    && limit.as_u64().is_some_and(|n| n > 0)
                    && verification == "machine_verifiable",
                format!("{label} requires a positive integer maximum for publication_counts."),
            ),
            "package_stem" => a.require(
                operator == "exact"
                    && requirements.contains(scope)
                    && limit
                        .as_str()
                        .is_some_and(|s| !s.contains('/') && bundle::safe_name(s))
                    && verification != "needs_author_confirmation",
                format!("{label} requires an exact output name stem for a declared package item."),
            ),
            "package_pages" | "package_bytes" => {
                a.require(operator == "max" && limit.as_u64().is_some_and(|n| n > 0) && requirements.contains(scope),
                    format!("{label} needs operator=max, a positive integer limit and a declared package item as scope."));
            }
            "page_justification" => {
                a.require(
                    verification == "needs_author_confirmation"
                        && operator == "above"
                        && limit.as_u64().is_some_and(|n| n > 0)
                        && requirements.contains(scope),
                    format!(
                        "{label} needs an above threshold, a package item and author confirmation."
                    ),
                );
            }
            "confirmation" => {
                a.require(verification=="needs_author_confirmation" && operator=="required",format!("{label} requires operator=required and verification=needs_author_confirmation."));
            }
            _ => a.findings.push(format!("{label}.metric is invalid.")),
        }
        if verification == "needs_author_confirmation" {
            a.required(r, &label, &["confirmation_id"]);
        }
    }
    for area in AREAS {
        match coverage.get(area) {
            None => a.findings.push(format!(
                "compliance.coverage is missing required area: {area}"
            )),
            Some(&"known") => a.require(
                rules.iter().any(|r| r["area"] == area),
                format!("Compliance coverage {area} is known but has no structured rule."),
            ),
            _ => (),
        }
    }
    for (path, area, metric, scope) in [
        ("/word_limit", "body", "word_count", "body"),
        ("/page_limit", "body", "page_count", "rendered_manuscript"),
        ("/title/word_limit", "title", "word_count", "title"),
        ("/abstract/word_limit", "abstract", "word_count", "abstract"),
        ("/figures/max_count", "figures", "count", "figures"),
        ("/tables/max_count", "tables", "count", "tables"),
        ("/references/max_count", "references", "count", "references"),
        (
            "/attachments/max_count",
            "attachments",
            "count",
            "attachments",
        ),
    ] {
        if let Some(limit) = p["format"].pointer(path).filter(|v| !v.is_null()) {
            a.require(
                rules.iter().any(|r| {
                    r["area"] == area
                        && r["metric"] == metric
                        && r["operator"] == "max"
                        && r["scope"] == scope
                        && r["limit"].as_f64() == limit.as_f64()
                }),
                format!(
                    "format{}={limit} must be mirrored exactly by a structured compliance rule.",
                    path.replace('/', ".")
                ),
            );
        }
    }
}
