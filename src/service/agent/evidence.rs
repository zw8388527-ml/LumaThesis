//! Bind the proposal and independent inspection to deterministic J4/J6 snapshots.
use super::*;

fn digest(v: &Value) -> String {
    hash(v.to_string())
}
fn sorted(p: &Value, key: &str, by: &[&str]) -> Value {
    let mut list = rows(p, key).to_vec();
    list.sort_by(|a, b| {
        by.iter()
            .map(|k| a[*k].as_str())
            .cmp(by.iter().map(|k| b[*k].as_str()))
    });
    Value::Array(list)
}
fn strings(p: &Value, key: &str) -> Value {
    let mut list = rows(p, key).to_vec();
    list.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
    Value::Array(list)
}
fn identity(role: &str, program: &Program, run_id: &str) -> Value {
    let mut v = json!({"principal_id":format!("{role}-{}",&program.sha256[..16]),"session_id":uuid(),"run_id":run_id,
        "independence_group":format!("{role}-{}",program.sha256)});
    v["provenance_sha256"] = json!(digest(&v));
    v["attestation_input_id"] = json!(format!("attestation:{role}:{run_id}"));
    v
}
fn attach(p: &mut Value, id: &Value) -> Result<()> {
    let key = field(id, "attestation_input_id")?;
    ensure!(
        p["input_artifacts"].is_null() || p["input_artifacts"].is_object(),
        "invalid input_artifacts"
    );
    ensure!(
        p["input_artifacts"].get(key).is_none(),
        "reserved attestation key"
    );
    p["input_artifacts"][key] = id.clone();
    Ok(())
}
fn research(t: &Value, p: &mut Value) -> Result<Value> {
    ensure!(
        p["network_status"] == "offline"
            || t["configuration"]["network_policy"]["allow_network"] == true,
        "online research disabled"
    );
    ensure!(
        rows(p, "conflicts").is_empty(),
        "resolve research conflicts first"
    );
    let mut coverage = p["coverage"].clone();
    ensure!(coverage.is_object(), "missing research coverage");
    for key in ["required_topics", "covered_topics", "source_ids"] {
        coverage[key] = strings(&coverage, key);
    }
    ensure!(
        rows(&coverage, "required_topics")
            .iter()
            .all(|x| rows(&coverage, "covered_topics").contains(x)),
        "incomplete topic coverage"
    );
    let mut known = std::collections::HashSet::new();
    for src in rows(p, "sources") {
        let id = field(src, "source_id")?;
        ensure!(known.insert(id), "duplicate source");
        let key = format!("source:{id}");
        let data = p["input_artifacts"]
            .get(&key)
            .or_else(|| t["base_inputs"].get(&key))
            .context("missing frozen source")?;
        ensure!(
            src["content_sha256"] == hash(format!("{data}\n")),
            "frozen source digest mismatch"
        );
        ensure!(
            matches!(
                src["availability"].as_str(),
                Some("accessible" | "lawful_frozen_cache")
            ) && src["access_basis"] != "none",
            "inaccessible source"
        );
    }
    for item in rows(p, "rules").iter().chain(std::iter::once(&coverage)) {
        for id in rows(item, "source_ids") {
            ensure!(
                known.contains(id.as_str().unwrap_or("")),
                "unknown source ID"
            );
            if item["enforcement"] == "hard" {
                ensure!(
                    rows(p, "sources").iter().any(|src| src["source_id"] == *id
                        && src["lane"] == "official"
                        && src["authority"] == "official_hard"
                        && src["officiality_verified"] == true),
                    "hard rules need a verified official source"
                );
            }
        }
    }
    p["research_scope_sha256"] = json!(digest(
        &json!({"direction_questions":strings(&p["direction"],"questions"),
        "target":p["target"],"required_topics":coverage["required_topics"]})
    ));
    Ok(
        json!({"direction":p["direction"],"target":p["target"],"network_status":p["network_status"],
        "research_scope_sha256":p["research_scope_sha256"],"producer":p["producer"],
        "sources":sorted(p,"sources",&["source_id"]),"rules":sorted(p,"rules",&["rule_id"]),
        "coverage":coverage,"conflicts":sorted(p,"conflicts",&["conflict_id"])}),
    )
}
fn verify_edges(p: &Value) -> Result<()> {
    let mut ids = std::collections::HashMap::new();
    for n in rows(p, "nodes") {
        ensure!(
            ids.insert(field(n, "node_id")?, n).is_none(),
            "duplicate graph node"
        );
    }
    let mut edges = std::collections::HashSet::new();
    let mut linked = std::collections::HashMap::<_, Vec<_>>::new();
    for e in rows(p, "edges") {
        let (a, b, relation) = (field(e, "from")?, field(e, "to")?, field(e, "relation")?);
        ensure!(
            ids.contains_key(a) && ids.contains_key(b) && a != b,
            "dangling graph edge"
        );
        ensure!(edges.insert((a, relation, b)), "duplicate edge");
        linked.entry(a).or_default().push((relation, b));
    }
    let mut count = 0;
    for (&claim, n) in ids.iter().filter(|(_, v)| v["core"] == true) {
        ensure!(
            n["node_type"] == "claim" && n["status"] == "verified",
            "core claim not verified"
        );
        count += 1;
        for (kind, forward, inverse) in [
            ("evidence", "supported_by", "supports"),
            ("result", "grounded_in", "grounds"),
            ("citation", "cited_context", "supports_context"),
            ("limitation", "limited_by", "limits"),
            ("warrant", "warranted_by", "warrants"),
            ("boundary", "bounded_by", "bounds"),
            ("counterevidence", "challenged_by", "challenges"),
        ] {
            ensure!(
                linked
                    .get(claim)
                    .is_some_and(|links| links.iter().any(|&(relation, other)| {
                        let item = ids[other];
                        (relation == forward || (kind == "citation" && relation == "cited_support"))
                            && item["node_type"] == kind
                            && item["status"] == "verified"
                            && edges.contains(&(other, inverse, claim))
                    })),
                "missing verified reciprocal {kind} for {claim}"
            );
        }
    }
    ensure!(count > 0, "no core claim");
    Ok(())
}
fn graph(t: &Value, p: &mut Value) -> Result<Value> {
    ensure!(
        t["contribution_decision"]["status"] == "resolved",
        "unconfirmed contribution"
    );
    p["contribution_decision"] = json!({"artifact_id":"contribution_boundary_decision","sha256":digest(&t["contribution_decision"])});
    // Rebind derived values. All other nodes must cite frozen inputs or existing artifacts.
    let previous = &t["stage_answers"]["awaiting_research"]["payload"];
    let inputs = p["input_artifacts"].clone();
    for node in records(p, "nodes")? {
        let key = field(node, "source_artifact_id")?;
        let derived = match key {
            "contribution_boundary_decision" => Some(&t["contribution_decision"]),
            "direction_authority" => Some(&previous["direction"]),
            "target_authority" => Some(&previous["target"]),
            _ => None,
        };
        if let Some(data) = derived {
            ensure!(data.is_object(), "missing authority");
            node["source_sha256"] = json!(digest(data));
        } else if let Some(data) = t["base_inputs"].get(key).or_else(|| inputs.get(key)) {
            ensure!(
                node["source_sha256"] == hash(format!("{data}\n")),
                "graph source mismatch: {key}"
            );
        } else {
            let artifact = files::artifact(t, &node["source_artifact_id"])?;
            ensure!(
                node["source_sha256"] == artifact["sha256"],
                "stale graph source"
            );
        }
    }
    verify_edges(p)?;
    Ok(
        json!({"contribution_decision":p["contribution_decision"],"nodes":sorted(p,"nodes",&["node_id"]),
        "edges":sorted(p,"edges",&["from","relation","to"]),"producer":p["producer"]}),
    )
}
pub(super) fn prepare(cfg: &Config, t: &Value, p: &mut Value, run_id: &str) -> Result<Value> {
    ensure!(
        p.get("challenger").is_none() && p.get("producer").is_none(),
        "host supplies both process identities"
    );
    let id = identity("producer", &cfg.program, run_id);
    attach(p, &id)?;
    p["producer"] = id;
    let (key, body) = if t["runner_stage"] == "awaiting_research" {
        ("research_snapshot_sha256", research(t, p)?)
    } else {
        ("graph_snapshot_sha256", graph(t, p)?)
    };
    p[key] = json!(digest(&body));
    Ok(json!({(key):p[key]}))
}
pub(super) fn accept(cfg: &Config, p: &mut Value, subject: Value, run_id: &str) -> Result<()> {
    let id = identity(
        "reviewer",
        cfg.reviewer.as_ref().unwrap_or(&cfg.program),
        run_id,
    );
    attach(p, &id)?;
    let mut challenger = subject;
    challenger["status"] = json!("pass");
    challenger["reviewer"] = id;
    challenger["objections"] = json!([]);
    p["challenger"] = challenger;
    Ok(())
}
