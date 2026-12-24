//! `ldx launcher ...`: Tauri v2 updater releases for the launcher itself.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};

use crate::api::{Api, LauncherPlatform};
use crate::ui;

/// The steps of `ldx launcher push`, as the live view lists them.
pub const STEPS: [&str; 2] = ["Upload files", "Publish"];

/// Parses `target=path`.
pub fn parse_pair(s: &str) -> Result<(String, PathBuf), String> {
    match s.split_once('=') {
        Some((t, p)) if !t.is_empty() && !p.is_empty() => Ok((t.to_string(), PathBuf::from(p))),
        _ => Err(format!("expected target=path, got {s:?}")),
    }
}

pub struct LauncherPush {
    pub version: String,
    pub channel: String,
    pub notes: String,
    pub files: Vec<(String, PathBuf)>,
    pub sigs: Vec<(String, PathBuf)>,
}

pub async fn push(api: &Api, args: LauncherPush) -> Result<()> {
    if args.files.is_empty() {
        bail!("at least one --file target=path is required");
    }
    let sigs: BTreeMap<&str, &PathBuf> = args.sigs.iter().map(|(t, p)| (t.as_str(), p)).collect();
    let mut platforms = BTreeMap::new();
    let mut paths = BTreeMap::new();
    for (target, path) in &args.files {
        let sig_path = sigs
            .get(target.as_str())
            .ok_or_else(|| anyhow!("no --sig given for target {target}"))?;
        let signature = std::fs::read_to_string(sig_path)
            .with_context(|| format!("cannot read {}", sig_path.display()))?
            .trim()
            .to_string();
        let meta =
            std::fs::metadata(path).with_context(|| format!("cannot read {}", path.display()))?;
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| anyhow!("bad file name: {}", path.display()))?
            .to_string();
        if platforms
            .insert(
                target.clone(),
                LauncherPlatform {
                    filename,
                    size: meta.len(),
                    signature,
                },
            )
            .is_some()
        {
            bail!("target {target} given twice");
        }
        paths.insert(target.clone(), path.clone());
    }
    for t in sigs.keys() {
        if !platforms.contains_key(*t) {
            bail!("--sig for target {t} has no matching --file");
        }
    }

    let out = ui::out();
    out.step(STEPS[0]);
    let created = api
        .launcher_create(&args.version, &args.channel, &args.notes, &platforms)
        .await?;
    let total = paths.len();
    out.totals(&format!("0 / {total}"));
    for (n, (target, path)) in paths.iter().enumerate() {
        let url = created
            .uploads
            .get(target)
            .ok_or_else(|| anyhow!("server returned no upload URL for {target}"))?;
        let data = tokio::fs::read(path)
            .await
            .with_context(|| format!("cannot read {}", path.display()))?;
        api.put_presigned(url, data.into())
            .await
            .with_context(|| format!("upload of {target}"))?;
        out.say(&format!("uploaded {target}"));
        out.totals(&format!("{} / {total}", n + 1));
    }
    out.done(None);
    out.step(STEPS[1]);
    api.launcher_publish(&created.launcher_release_id).await?;
    wait_published(api, &created.launcher_release_id).await?;
    out.done(Some(&format!("live on channel \"{}\"", args.channel)));
    out.result(&format!(
        "launcher release {} version {} published on {}",
        created.launcher_release_id, args.version, args.channel
    ));
    Ok(())
}

/// Publishing is queued on the server (HTTP 202); poll the list until the job finishes.
async fn wait_published(api: &Api, lrid: &str) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(300);
    let mut errors = 0;
    loop {
        let list = match api.launcher_list().await {
            Ok(l) => {
                errors = 0;
                l
            }
            Err(e) => {
                errors += 1;
                if errors >= 5 {
                    return Err(e.context("giving up polling launcher releases"));
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
        };
        let item = list
            .as_array()
            .and_then(|a| a.iter().find(|r| r["launcher_release_id"] == lrid));
        match item.and_then(|r| r["status"].as_str()) {
            Some("published") => return Ok(()),
            Some("failed") => bail!(
                "launcher release {lrid} failed: {}",
                item.and_then(|r| r["error"].as_str())
                    .unwrap_or("unknown error")
            ),
            _ => {}
        }
        if Instant::now() > deadline {
            bail!("timed out waiting for launcher release {lrid} to publish");
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

pub async fn republish(api: &Api, lrid: &str, version: &str) -> Result<()> {
    let v = api.launcher_republish(lrid, version).await?;
    // The server creates a new launcher release and publishes it in a job.
    let new_id = v
        .get("launcher_release_id")
        .and_then(|x| x.as_str())
        .ok_or_else(|| anyhow!("republish response has no launcher_release_id"))?;
    wait_published(api, new_id).await?;
    println!("launcher release {new_id} version {version} published");
    Ok(())
}
