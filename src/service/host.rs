//! In-process host companion. Only the read-only wait repeats on normal timeouts.
use super::*;
#[derive(clap::Args)]
pub struct Host {
    #[command(flatten)]
    profile: Profile,
    /// tools, call, snapshot, wait, methods or an exact MCP tool name.
    operation: String,
    #[arg(long)]
    tool: Option<String>,
    #[arg(long)]
    task_id: Option<String>,
    #[arg(long, conflicts_with = "arguments_file")]
    arguments: Option<String>,
    /// A single MCP arguments object. Use - for standard input.
    #[arg(long)]
    arguments_file: Option<PathBuf>,
    #[arg(long)]
    summary: bool,
    #[arg(long)]
    after_version: Option<u64>,
    #[arg(long, default_value_t = 50.0)]
    wait_seconds: f64,
    #[arg(long)]
    once: bool,
    #[arg(long)]
    local: bool,
    #[arg(long)]
    stage: Option<String>,
    /// Exact skill path, e.g. paper-spine/references/research.md.
    #[arg(long)]
    resource: Vec<String>,
    #[arg(long)]
    include_text: bool,
    #[arg(long, default_value_t = 1)]
    start_line: usize,
    #[arg(long, default_value_t = 200)]
    max_lines: usize,
    #[arg(long, default_value_t = 8000)]
    max_chars: usize,
    #[arg(long)]
    expect_sha256: Option<String>,
    #[arg(long,default_value="json",value_parser=["json","text"])]
    format: String,
}
impl Host {
    pub(super) fn run(self) -> Result<()> {
        if self.local && self.operation == "methods" {
            return self.methods("intake");
        }
        let s = Service::new(Profile {
            profile_root: self.profile.profile_root.clone(),
            reviewer_id: self.profile.reviewer_id.clone(),
            legacy_root: self.profile.legacy_root.clone(),
        })?;
        let id = || self.task_id.as_deref().context("expected --task-id");
        let result = match self.operation.as_str() {
            "tools" => {
                let tools = protocol::tools(s.reviewer.is_some());
                if let Some(name) = &self.tool {
                    tools
                        .iter()
                        .find(|v| v["name"] == *name)
                        .context("unknown tool")?
                        .clone()
                } else {
                    json!({"tools":tools})
                }
            }
            "methods" => {
                let t = task(&s.db()?, id()?)?;
                return self.methods(field(&t, "stage")?);
            }
            "snapshot" => task(&s.db()?, id()?)?,
            "wait" => loop {
                let after = self.after_version.context("expected --after-version")?;
                let reply=s.invoke("paperspine_wait_for_task_change",json!({"task_id":id()?,"after_version":after,"timeout_seconds":self.wait_seconds}))?;
                if self.once || reply["changed"] == true {
                    break reply;
                }
            },
            op => {
                let name = if op == "call" {
                    self.tool.as_deref().context("expected --tool")?
                } else {
                    op
                };
                let mut args: Value = match (&self.arguments, &self.arguments_file) {
                    (Some(value), _) => serde_json::from_str(value)?,
                    (_, Some(path)) if path != Path::new("-") => crate::load(path)?,
                    _ => serde_json::from_reader(io::stdin().lock().take(8 * 1024 * 1024))?,
                };
                if let Some(id) = &self.task_id {
                    let req = if args.get("request").is_some() {
                        &mut args["request"]
                    } else {
                        &mut args
                    };
                    ensure!(
                        req.is_object() && req.get("task_id").is_none_or(|existing| existing == id),
                        "task_id mismatch"
                    );
                    req["task_id"] = json!(id);
                }
                s.invoke(name, args)?
            }
        };
        if self.summary && result["events"].is_array() {
            println!(
                "{}",
                json!({"task_id":result["task_id"],"task_version":result["task_version"],"workspace_root":result["workspace_root"],"title":result["title"],"configuration":result["configuration"],"stage":result["stage"],"status":result["status"],"artifacts":rows(&result,"artifacts").len(),"findings":rows(&result,"findings").len(),"last_event":rows(&result,"events").last(),"readiness":result["readiness"]})
            );
        } else {
            println!("{result}");
        }
        Ok(())
    }
    fn methods(&self, stage: &str) -> Result<()> {
        let stage = self.stage.as_deref().unwrap_or(stage);
        let resource = match stage {
            "intake" => "intake",
            "research" => "research",
            "contribution" => "contribution",
            "evidence" => "results-validation",
            "draft" => "reference-guided-writing",
            "figure" => "scientific-figure-workflow",
            "review" => "evidence-grounded-review",
            "delivery" => "build",
            _ => bail!("unknown stage"),
        };
        let mut files = self.resource.clone();
        if files.is_empty() {
            files.push(format!("paper-spine/references/{resource}.md"));
        }
        ensure!(
            self.start_line >= 1 && self.max_lines > 0 && self.max_chars > 0,
            "invalid page"
        );
        ensure!(
            files.len() == 1 || (self.format == "json" && self.expect_sha256.is_none()),
            "select one resource"
        );
        let mut pages = Vec::new();
        for name in files {
            let (_, text) = crate::skills::FILES
                .iter()
                .find(|(path, _)| *path == name || path.strip_prefix("paper-spine/") == Some(&name))
                .context("unknown bundled resource")?;
            let digest = hash(text);
            ensure!(
                self.expect_sha256.as_ref().is_none_or(|h| *h == digest),
                "resource changed"
            );
            let lines = text.split_inclusive('\n').collect::<Vec<_>>();
            ensure!(self.start_line <= lines.len(), "start line outside text");
            let mut page = json!({"path":name,"sha256":digest,"lines":lines.len()});
            if self.include_text || self.format == "text" {
                let mut body = String::new();
                let mut next = self.start_line;
                let mut count = 0;
                for line in lines.iter().skip(next - 1).take(self.max_lines) {
                    count += line.chars().count();
                    if count > self.max_chars {
                        break;
                    }
                    body.push_str(line);
                    next += 1;
                }
                ensure!(!body.is_empty(), "increase --max-chars for this line");
                if self.format == "text" {
                    print!("{body}");
                    return Ok(());
                }
                page["text"] = json!(body);
                page["start_line"] = json!(self.start_line);
                page["next_start_line"] = json!((next <= lines.len()).then_some(next));
            }
            pages.push(page);
        }
        println!("{}", json!({"stage":stage,"resources":pages}));
        Ok(())
    }
}
