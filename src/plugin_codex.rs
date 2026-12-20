//! Register only our local marketplace. A pre-existing source with the same
//! name must never be taken over. Use the Codex CLI instead of editing TOML.
use super::{MARKET, Release, State};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{path::Path, process::Command};

const SELECTOR: &str = "lumathesis@lumathesis-local";

fn codex(args: &[&str]) -> Result<Value> {
    let run = |program: &str| {
        Command::new(program)
            .arg("plugin")
            .args(args)
            .arg("--json")
            .output()
    };
    let result = run("codex");
    #[cfg(windows)]
    let result = match result {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => run("codex.cmd"),
        other => other,
    };
    let output = result.context("install the Codex CLI to activate the plugin")?;
    ensure!(
        output.status.success(),
        "codex plugin {} failed: {} {}",
        args[0],
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice(&output.stdout).context("unexpected Codex CLI response")
}

fn registered_market() -> Result<Option<String>> {
    let result = codex(&["marketplace", "list"])?;
    let markets = result["marketplaces"]
        .as_array()
        .context("invalid marketplaces")?;
    let mut matches = markets.iter().filter(|m| m["name"] == MARKET);
    let first = matches.next();
    ensure!(matches.next().is_none(), "ambiguous LumaThesis marketplace");
    first
        .map(|m| {
            m["root"]
                .as_str()
                .map(str::to_owned)
                .context("invalid marketplace root")
        })
        .transpose()
}

fn installed() -> Result<Option<Value>> {
    let plugins = codex(&["list", "--marketplace", MARKET])?;
    let plugins = plugins["installed"]
        .as_array()
        .context("invalid plugin list")?;
    ensure!(
        plugins.iter().all(|v| v["pluginId"] == SELECTOR),
        "marketplace contains other installed plugins"
    );
    Ok(plugins.first().cloned())
}

fn verify(dest: &Path, r: &Release) -> Result<()> {
    let root =
        registered_market()?.context("marketplace is not registered in this Codex profile")?;
    ensure!(
        Path::new(&root).canonicalize()? == r.root(dest).canonicalize()?,
        "the Codex marketplace belongs to another installation"
    );
    let info = installed()?.context("plugin not installed in this Codex profile")?;
    ensure!(
        info["version"] == r.version && info["enabled"] == true,
        "wrong version or disabled plugin"
    );
    Ok(())
}

fn sync(dest: &Path, from: Option<&Release>, to: Option<&Release>) -> Result<()> {
    if let Some(root) = registered_market()? {
        let current = from.context("lumathesis-local already belongs to another installation")?;
        ensure!(
            Path::new(&root).canonicalize()? == current.root(dest).canonicalize()?,
            "refusing to replace another marketplace"
        );
        if installed()?.is_some() {
            codex(&["remove", SELECTOR])?;
            ensure!(installed()?.is_none(), "Codex did not remove the plugin");
        }
        codex(&["marketplace", "remove", MARKET])?;
    }
    if let Some(r) = to {
        let market = r.root(dest);
        codex(&[
            "marketplace",
            "add",
            market.to_str().context("invalid path")?,
        ])?;
        codex(&["add", SELECTOR])?;
        verify(dest, r)?;
    }
    Ok(())
}

pub(super) fn diagnose(dest: &Path, state: &State) -> Result<Value> {
    if state.registered {
        verify(
            dest,
            state.active.as_ref().context("no active installation")?,
        )?;
        Ok(json!({"selector":SELECTOR,"verified":true}))
    } else {
        Ok(json!({"selector":SELECTOR,"registered":false}))
    }
}

/// A failed registration or receipt write restores the prior registration.
pub(super) fn commit(
    dest: &Path,
    old: &State,
    next: &State,
    write: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let from = old.active.as_ref().filter(|_| old.registered);
    let to = next.active.as_ref().filter(|_| next.registered);
    if from.is_none() && to.is_none() {
        return write();
    }
    if let Some(r) = from {
        verify(dest, r)?;
    } else {
        ensure!(
            registered_market()?.is_none(),
            "refusing to take over an existing Codex marketplace"
        );
    }
    if from.map(|r| &r.id) == to.map(|r| &r.id) {
        return write();
    }
    if let Err(err) = sync(dest, from, to).and_then(|_| write()) {
        // A CLI error may occur before any changes, or halfway through removal.
        let recovery = (|| -> Result<()> {
            if let Some(r) = from
                && verify(dest, r).is_ok()
            {
                return Ok(());
            }
            if let Some(r) = from
                && let Some(root) = registered_market()?
                && Path::new(&root).canonicalize()? == r.root(dest).canonicalize()?
            {
                return sync(dest, from, from);
            }
            sync(dest, to, from)
        })();
        if let Err(second) = recovery {
            bail!(
                "plugin change failed ({err:#}), previous registration could not be restored ({second:#})"
            );
        }
        return Err(err.context("plugin change failed, previous registration restored"));
    }
    Ok(())
}
