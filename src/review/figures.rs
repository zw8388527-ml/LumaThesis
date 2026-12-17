//! Verify the binding from a figure request through its frozen reference
//! plan, final mapping, publication asset and manuscript label.
use super::*;
use crate::{sha, within};
use sha2::{Digest, Sha256};

type Ledger = HashMap<String, String>;
type Notes = Vec<String>;
const STORY: &[&str] = &[
    "figure_role",
    "caption",
    "claim",
    "scientific_question",
    "intended_conclusion",
    "claim_boundary",
    "results_units",
    "hero_panel",
    "panels",
];
fn digest(v: &Value, exclude: &str) -> String {
    // serde_json's default map uses sorted keys (including nested objects).
    let mut unsigned = v.clone();
    if let Some(o) = unsigned.as_object_mut() {
        o.remove(exclude);
    }
    format!("{:x}", Sha256::digest(format!("{unsigned}\n")))
}
fn binding(root: &Path, b: &Value, key: &str, label: &str, errors: &mut Notes) -> Option<Value> {
    if !b.is_object() {
        errors.push(format!("{label} binding is required"));
        return None;
    }
    let value = match within(root, s(&b["path"])).and_then(|p| load(&p)) {
        Ok(v) if v.is_object() => v,
        Ok(_) => {
            errors.push(format!("{label} must be an object"));
            return None;
        }
        Err(e) => {
            errors.push(format!("{label} missing or invalid: {e:#}"));
            return None;
        }
    };
    if value[key] != digest(&value, key) {
        errors.push(format!("{label}.{key} does not recompute"));
    }
    if b["sha256"] != value[key] {
        errors.push(format!("{label} binding does not match {key}"));
    }
    Some(value)
}
fn file_hash(root: &Path, item: &Value, errors: &mut Notes) -> Option<String> {
    let path = s(&item["path"]);
    match within(root, path).and_then(|p| sha(&p)) {
        Ok(hash) if hash == item["sha256"] => Some(hash),
        Ok(_) => {
            errors.push(format!("asset hash changed: {path}"));
            None
        }
        Err(e) => {
            errors.push(format!(
                "asset is missing or outside output directory: {path} ({e})"
            ));
            None
        }
    }
}
fn ledger(root: &Path, raw: &Value, errors: &mut Notes) -> Ledger {
    let mut ledger = Ledger::new();
    let loc = &raw["figure_reference_asset_ledger"];
    if loc.is_null() {
        return ledger;
    }
    let data = match within(root, s(loc)).and_then(|p| load(&p)) {
        Ok(data) if data["artifacts"].is_array() => data,
        _ => {
            errors.push("Invalid figure reference asset ledger".into());
            return ledger;
        }
    };
    for item in arr(&data["artifacts"]) {
        let id = s(&item["artifact_id"]);
        if id.is_empty() || ledger.contains_key(id) {
            errors.push(format!("Missing or duplicate ledger artifact_id '{id}'"));
        } else if let Some(hash) = file_hash(root, item, errors) {
            ledger.insert(id.to_owned(), hash);
        }
    }
    ledger
}
fn recorded(ledger: &Ledger, obj: &Value, id: &str, hash: &str) -> bool {
    ledger.get(s(&obj[id])).is_some_and(|h| h == s(&obj[hash]))
}
fn valid_box(v: &Value) -> bool {
    let numbers = arr(v).iter().filter_map(Value::as_f64).collect::<Vec<_>>();
    matches!(numbers.as_slice(),[x,y,w,h] if arr(v).len()==4&&*x>=0.&&*y>=0.&&*w>0.&&*h>0.&&x+w<=1.&&y+h<=1.)
}
fn strings(v: &Value) -> HashSet<&str> {
    arr(v).iter().map(s).collect()
}
fn required(obj: &Value, fields: &[&str], label: &str, errors: &mut Notes) {
    for field in fields {
        if blank(&obj[*field]) {
            errors.push(format!("{label}.{field} is required"));
        }
    }
}
fn hash_string(v: &Value) -> bool {
    let value = s(v);
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}
fn plan_checks(plan: &Value, request: &Value, ledger: &Ledger, errors: &mut Notes) {
    if plan["contract"] != "paperspine5.figure-reference-plan"
        || plan["schema_version"] != "1.0"
        || plan["external_action_authorized"] != false
        || !matches!(
            s(&plan["authority_table_version"]),
            "paper-spine/references/figure-reference-mapping.md#1.0"
                | "PAPERSPINE_VERA_FIGURE_MAPPING.md#MASTER_FROZEN_V1"
                | "PAPERSPINE_VERA_FIGURE_MAPPING.md#MASTER_FROZEN_V3"
        )
    {
        errors.push(
            "Invalid reference plan contract, version, authority or external boundary".into(),
        );
    }
    let auth = &plan["mapping_authority"];
    let mut signed = json!({});
    for name in [
        "authority_kind",
        "principal_id",
        "session_id",
        "run_id",
        "attestation_input_id",
    ] {
        if s(&auth[name]).is_empty() {
            errors.push(format!("Missing mapping_authority.{name}"));
        }
        signed[name] = auth[name].clone();
    }
    if auth["authority_kind"] != "paperspine_master"
        || auth["provenance_sha256"] != digest(&signed, "provenance_sha256")
    {
        errors.push("Invalid authority identity or provenance_sha256".into());
    }
    let panels = arr(&request["panels"])
        .iter()
        .map(|p| s(&p["panel_id"]))
        .collect::<HashSet<_>>();
    if plan["figure"]["figure_id"] != request["figure_id"]
        || strings(&plan["figure"]["panel_ids"]) != panels
    {
        errors.push("Reference plan figure or panels differ from request".into());
    }
    for (target, source) in [
        ("question", "scientific_question"),
        ("claim_boundary", "claim_boundary"),
        ("intended_conclusion", "intended_conclusion"),
        ("hero_panel_id", "hero_panel"),
    ] {
        if !plan["scientific_story"].is_object()
            || plan["scientific_story"][target] != request[source]
        {
            errors.push(format!("Reference plan scientific_story changed {target}"));
        }
    }
    let assets = arr(&plan["reference_assets"]);
    let guided = plan["design_provenance"] == "reference_guided";
    if !plan["reference_assets"].is_array()
        || if guided {
            assets.is_empty()
        } else {
            plan["design_provenance"] != "original_no_reference"
                || !assets.is_empty()
                || s(&plan["original_design_rationale"]).is_empty()
        }
    {
        errors.push(
            "Declare reference_guided assets or original_no_reference with a rationale".into(),
        );
    }
    let mut refs = HashSet::new();
    let mut ref_panels = HashSet::new();
    for asset in assets {
        let id = s(&asset["reference_id"]);
        if id.is_empty() || !refs.insert(id) {
            errors.push(format!("Invalid or duplicate reference_id '{id}'"));
        }
        for (key, hash) in [
            ("source_id", "source_content_sha256"),
            ("asset_id", "asset_sha256"),
            ("preview_artifact_id", "preview_sha256"),
        ] {
            if !recorded(ledger, asset, key, hash) {
                errors.push(format!("{id}.{key} is absent or stale in the byte ledger"));
            }
        }
        if arr(&asset["panels"]).is_empty() {
            errors.push(format!("{id}.panels must be non-empty"));
        }
        for panel in arr(&asset["panels"]) {
            let pid = s(&panel["panel_id"]);
            if pid.is_empty() || !ref_panels.insert((id, pid)) {
                errors.push(format!("Missing or duplicate reference panel {id}/{pid}"));
            }
            if !valid_box(&panel["bbox_normalized"]) {
                errors.push(format!("Invalid bounding box for {id}/{pid}"));
            }
            required(
                panel,
                &[
                    "layout_role",
                    "mark_type",
                    "encodings",
                    "visual_hierarchy",
                    "reading_order",
                    "transferable_features",
                    "prohibited_transfer",
                ],
                pid,
                errors,
            );
            let prohibited = strings(&panel["prohibited_transfer"]);
            if !["data", "values", "labels", "claims", "wording"]
                .iter()
                .all(|item| prohibited.contains(item))
            {
                errors.push(format!("{pid}.prohibited_transfer is incomplete"));
            }
        }
    }
    let mut mapped = HashSet::new();
    let mut used = HashSet::new();
    for row in arr(&plan["domain_mappings"]) {
        let pid = s(&row["current_panel_id"]);
        mapped.insert(pid);
        if row["source_kind"] == "reference_panel" {
            let id = s(&row["reference_id"]);
            used.insert(id);
            if !ref_panels.contains(&(id, s(&row["reference_panel_id"]))) {
                errors.push(format!("{pid} points to an unknown reference panel"));
            }
        } else if row["source_kind"] != "original_component" {
            errors.push(format!("Invalid source_kind for {pid}"));
        }
        required(
            row,
            &[
                "evidence_anchor_ids",
                "data_bindings",
                "semantic_transform",
                "retained_differences",
            ],
            pid,
            errors,
        );
    }
    if mapped.is_empty() || mapped != panels || used != refs {
        errors.push("domain_mappings must cover every panel and reference".into());
    }
}

fn final_mapping(m: &Value, plan: &Value, body: &Value, ledger: &Ledger, errors: &mut Notes) {
    if m["contract"] != "paperspine5.figure-reference-mapping"
        || m["schema_version"] != "1.0"
        || m["external_action_authorized"] != false
        || m["plan_binding"]["sha256"] != plan["plan_sha256"]
    {
        errors.push("Invalid final mapping contract or plan binding".into());
    }
    for field in [
        "mapping_id",
        "mapping_authority",
        "subject",
        "figure",
        "design_provenance",
        "original_design_rationale",
        "reference_assets",
        "scientific_story",
        "domain_mappings",
        "grammar_reuse_justification",
    ] {
        if m[field] != plan[field] {
            errors.push(format!("Changed frozen plan field {field}"));
        }
    }
    let a = &m["assets"];
    let publication = &a["publication"]["sha256"];
    let candidates = arr(&a["candidates"]);
    if !hash_string(publication)
        || &a["selected"]["sha256"] != publication
        || &body["publication_asset"]["sha256"] != publication
        || !std::iter::once(&a["current"])
            .chain(candidates)
            .any(|asset| &asset["sha256"] == publication)
    {
        errors
            .push("Publication hash must match selected candidate and figure_body_contract".into());
    }
    let mut required_hashes = HashSet::new();
    for binding in [&a["selected"], &a["publication"], &a["editable_source"]]
        .into_iter()
        .chain(candidates)
        .chain(a.get("current").filter(|v| !v.is_null()))
    {
        if !recorded(ledger, binding, "artifact_id", "sha256") {
            errors.push("An asset is absent or stale in the byte ledger".into());
        }
        required_hashes.insert(s(&binding["sha256"]));
    }
    let bg = &m["background"];
    if &bg["asset_sha256"] != publication
        || bg["probe_version"] != "paperspine-neutral-background/1.0"
        || !hash_string(&bg["probe_render_sha256"])
        || bg["final_surface_status"] != "PASS"
        || bg["receipt_sha256"] != digest(bg, "receipt_sha256")
    {
        errors.push("Background receipt invalid, stale or unprobed".into());
    }
    for reg in std::iter::once(&bg["canvas"])
        .chain(arr(&bg["axes"]))
        .chain(arr(&bg["panels"]))
    {
        if reg["status"] != "PASS"
            || !matches!(s(&reg["detected_background"]), "transparent" | "pure_white")
            || !valid_box(&reg["bbox_normalized"])
        {
            errors.push("Background contains a colored or unverified region".into());
            break;
        }
    }
    let covered = arr(&bg["panels"])
        .iter()
        .map(|p| s(&p["region_id"]))
        .collect::<HashSet<_>>();
    if covered != strings(&m["figure"]["panel_ids"]) {
        errors.push("Background does not cover all panels".into());
    }
    let review = &m["independent_review"];
    let producers = strings(&review["producer_ids"]);
    let reviewer = s(&review["reviewer_id"]);
    if reviewer.is_empty()
        || producers.contains(reviewer)
        || !producers.contains(s(&m["figure"]["producer_id"]))
    {
        errors.push("independent_review does not separate reviewer from all producers".into());
    }
    let assets = arr(&m["reference_assets"]);
    let references = assets
        .iter()
        .map(|r| s(&r["asset_sha256"]))
        .collect::<HashSet<_>>();
    if review["status"] != "PASS"
        || &review["selected_sha256"] != publication
        || strings(&review["reviewed_reference_hashes"]) != references
        || strings(&review["reviewed_asset_hashes"]) != required_hashes
    {
        errors.push("Independent review omits assets or selected publication hash".into());
    }
    let side = &m["side_by_side"];
    let left = &side["left"];
    let right = &side["right"]["preview"];
    let preview = &left["preview"];
    let left_valid = if m["design_provenance"] == "reference_guided" {
        left["kind"] == "reference_asset"
            && assets.iter().any(|r| {
                r["reference_id"] == left["reference_id"]
                    && r["asset_sha256"] == preview["source_asset_sha256"]
            })
    } else {
        left["kind"] == "original_no_reference"
            || left["kind"] == "original_asset"
                && preview.is_object()
                && a["current"].is_object()
                && preview["source_asset_sha256"] == a["current"]["sha256"]
    };
    if !left_valid
        || side["layout"] != "side_by_side"
        || side["status"] != "PASS"
        || &right["source_asset_sha256"] != publication
        || !recorded(ledger, side, "surface_artifact_id", "surface_sha256")
        || !recorded(ledger, right, "preview_artifact_id", "preview_sha256")
        || (!preview.is_null()
            && !recorded(ledger, preview, "preview_artifact_id", "preview_sha256"))
    {
        errors.push("side_by_side previews or comparison surface are missing or stale".into());
    }
    let check = &m["verification"];
    if check["status"] != "PASS"
        || [
            "mapping_complete",
            "asset_hashes_match",
            "background_compliant",
            "story_aligned",
            "final_render_inspected",
        ]
        .iter()
        .any(|k| check[*k] != true)
    {
        errors.push("Final verification incomplete".into());
    }
}
fn safe_id(id: &str) -> bool {
    !matches!(id, "" | "." | "..")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}
fn story_fields(req: &Value, id: &str, errors: &mut Notes) {
    required(req, STORY, id, errors);
    if let Some(decision) = req.get("decision")
        && !matches!(s(decision), "keep" | "redesign" | "create")
    {
        errors.push(format!("{id}.decision is invalid"));
    }
    if arr(&req["results_units"]).is_empty()
        || arr(&req["results_units"]).iter().any(|u| s(u).is_empty())
    {
        errors.push(format!("{id}.results_units must name Results units"));
    }
    if req["figure_kind"] == "data" && blank(&req["source_data"]) {
        errors.push(format!("{id}.source_data is required for data figures"));
    }
    let mut ids = HashSet::new();
    for panel in arr(&req["panels"]) {
        let pid = s(&panel["panel_id"]);
        if !safe_id(pid) || !ids.insert(pid) {
            errors.push(format!("{id}.panel_id must be unique and safe"));
        }
        required(
            panel,
            &[
                "panel_id",
                "question",
                "role",
                "evidence_anchor",
                "intended_reading",
            ],
            pid,
            errors,
        );
    }
    if !ids.contains(s(&req["hero_panel"])) {
        errors.push(format!("{id}.hero_panel must name one declared panel"));
    }
}

fn uncomment(tex: &str) -> String {
    tex.lines()
        .map(|line| {
            let end = line.match_indices('%').find(|(idx, _)| {
                line[..*idx]
                    .chars()
                    .rev()
                    .take_while(|c| *c == '\\')
                    .count()
                    % 2
                    == 0
            });
            &line[..end.map_or(line.len(), |(idx, _)| idx)]
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn check(root: &Path, phase: &str, story: bool) -> Value {
    let path = root.join("figure_requests.json");
    let mut errors = vec![];
    let raw = load_or_note(&path, &mut errors);
    let requests = arr(&raw["figures"]);
    if requests.is_empty() {
        errors.push("figures must be a non-empty list".into());
    }
    let ledger = ledger(root, &raw, &mut errors);
    let mut body = Value::Null;
    let mut visual = Value::Null;
    let mut main = String::new();
    let mut includes = String::new();
    if phase == "final" {
        body = load_or_note(&root.join("figure_body_contract.json"), &mut errors);
        if story {
            if body["schema_version"] != "1.0"
                || body["contract_type"] != "paperspine.figure.body"
                || body["status"] != "PASS"
            {
                errors.push("Invalid figure_body_contract.json identity or status".into());
            }
            visual = load_or_note(&root.join("visual_audit_manifest.json"), &mut errors);
            main = uncomment(&read_or_note(
                &root.join("final_paper/main.tex"),
                &mut errors,
            ));
            let include = root.join("final_paper/figure_includes.tex");
            if include.is_file() {
                includes = uncomment(&read_or_note(&include, &mut errors));
            }
        }
    }
    let mut bodies = HashMap::new();
    for b in arr(&body["figures"]) {
        let id = s(&b["figure_id"]);
        if id.is_empty() || bodies.insert(id, b).is_some() {
            errors.push(format!("Missing or duplicate figure body id '{id}'"));
        }
    }
    let mut ids = HashSet::new();
    let mut labels = HashSet::new();
    for (i, req) in requests.iter().enumerate() {
        let id = s(&req["figure_id"]);
        if !safe_id(id) || !ids.insert(id) {
            errors.push(format!("figures[{i}].figure_id must be unique and safe"));
        }
        if story {
            story_fields(req, id, &mut errors);
        }
        let plan = binding(
            root,
            &req["reference_plan"],
            "plan_sha256",
            &format!("figures[{i}].reference_plan"),
            &mut errors,
        );
        if let Some(p) = &plan {
            plan_checks(p, req, &ledger, &mut errors);
        }
        if phase != "final" {
            continue;
        }
        let b = bodies.get(id).copied().unwrap_or(&Value::Null);
        if let (Some(p), Some(m)) = (
            plan,
            binding(
                root,
                &req["final_mapping"],
                "mapping_sha256",
                &format!("figures[{i}].final_mapping"),
                &mut errors,
            ),
        ) {
            final_mapping(&m, &p, b, &ledger, &mut errors);
        }
        if !story {
            continue;
        }
        let label = match s(&req["label"]) {
            "" => format!("fig:{id}"),
            v => v.to_owned(),
        };
        if !labels.insert(label.clone()) {
            errors.push(format!("Duplicate figure label {label}"));
        }
        if !arr(&visual["figures"])
            .iter()
            .any(|item| item["figure_id"] == label)
        {
            errors.push(format!("Final visual audit does not cover {label}"));
        }
        if b["label"] != label {
            errors.push(format!("Body contract missing or changed label {label}"));
        }
        for field in STORY.iter().copied().chain(["figure_kind"]) {
            if req[field] != b[field] {
                errors.push(format!("Figure body contract changed {id}.{field}"));
            }
        }
        file_hash(root, &b["publication_asset"], &mut errors);
        if !b["editable_source"].is_null() {
            file_hash(root, &b["editable_source"], &mut errors);
        }
        let marker = format!("\\label{{{label}}}");
        if !main.contains(&marker) && !includes.contains(&marker) {
            errors.push(format!(
                "Final LaTeX does not declare requested figure label: {label}"
            ));
        }
        if !["ref", "autoref", "cref", "Cref"]
            .iter()
            .any(|command| main.contains(&format!("\\{command}{{{label}}}")))
        {
            errors.push(format!(
                "Final manuscript body does not reference requested figure label: {label}"
            ));
        }
    }
    json!({"request_path":path,"phase":phase,"ok":errors.is_empty(),"figure_count":requests.len(),"findings":errors})
}
