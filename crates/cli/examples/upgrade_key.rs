//! The keys that sign ldx's release list (`ldx/latest.json`), which `ldx upgrade` checks before it reads anything.
//!
//!   cargo run -p ludix-cli --example upgrade_key -- generate <folder> <name>
//!       Writes <folder>/<name>.key (the secret key) and <folder>/<name>.pub, owner-only where the system allows it,
//!       and never overwrites. Prints only the public key: it goes into PRODUCTION_KEYS or DEV_KEYS in
//!       crates/cli/src/upgrade.rs. The secret key is never printed: copy the file's contents into the CI secret,
//!       or keep it offline (the backup key).
//!
//!   LDX_UPGRADE_KEY="$(cat <name>.key)" cargo run -p ludix-cli --example upgrade_key -- sign <latest.json> <version>
//!       Writes <latest.json>.minisig with the trusted comment `ldx <version> <date>`, after checking that the list
//!       names that version. The release workflow runs this through scripts/ldx-sign-list.sh, in a step of its own.
//!
//!   cargo run -p ludix-cli --example upgrade_key -- verify <latest.json> <version> production|dev
//!       Checks <latest.json>.minisig with ldx's own check against the keys compiled into ldx for that environment
//!       (PRODUCTION_KEYS or DEV_KEYS, from this same source), and that it names <version>. The release workflow runs
//!       it before anything is uploaded, so a list no `ldx upgrade` would accept is never published.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["generate", folder, name] => generate(Path::new(folder), name),
        ["sign", file, version] => sign(Path::new(file), version),
        ["verify", file, version, env] => verify(Path::new(file), version, env),
        _ => Err("usage: upgrade_key generate <folder> <name> | upgrade_key sign <latest.json> <version> | \
                  upgrade_key verify <latest.json> <version> production|dev"
            .into()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("upgrade_key: {e}");
            ExitCode::FAILURE
        }
    }
}

type R = Result<(), String>;

fn new_private_file(path: &Path, data: &[u8]) -> R {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(path).map_err(|e| {
        format!(
            "cannot create {} ({e}); it is never overwritten",
            path.display()
        )
    })?;
    f.write_all(data)
        .and_then(|()| f.sync_all())
        .map_err(|e| format!("writing {}: {e}", path.display()))
}

fn generate(folder: &Path, name: &str) -> R {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("the name may hold only letters, digits, - and _".into());
    }
    if !folder.is_dir() {
        return Err(format!("{} is not a folder", folder.display()));
    }
    let (key, public): (PathBuf, PathBuf) = (
        folder.join(format!("{name}.key")),
        folder.join(format!("{name}.pub")),
    );
    for p in [&key, &public] {
        if p.exists() {
            return Err(format!(
                "{} already exists; it is never overwritten",
                p.display()
            ));
        }
    }
    let kp = minisign::KeyPair::generate_unencrypted_keypair().map_err(|e| e.to_string())?;
    let sk = kp
        .sk
        .to_box(Some(&format!("ldx release list key {name}")))
        .map_err(|e| e.to_string())?
        .into_string();
    let pk_b64 = kp.pk.to_base64();
    let pk = kp.pk.to_box().map_err(|e| e.to_string())?.into_string();
    new_private_file(&key, sk.as_bytes())?;
    new_private_file(&public, pk.as_bytes())?;
    println!(
        "secret key: {} (not printed; never commit it)",
        key.display()
    );
    println!("public key: {pk_b64}");
    Ok(())
}

fn sign(file: &Path, version: &str) -> R {
    let secret =
        std::env::var("LDX_UPGRADE_KEY").map_err(|_| "LDX_UPGRADE_KEY is not set".to_string())?;
    let sk = minisign::SecretKeyBox::from_string(secret.trim())
        .and_then(minisign::SecretKey::from_unencrypted_box)
        .map_err(|_| {
            "LDX_UPGRADE_KEY is not a minisign secret key (without a password)".to_string()
        })?;
    let data = std::fs::read(file).map_err(|e| format!("reading {}: {e}", file.display()))?;
    let listed: serde_json::Value = serde_json::from_slice(&data)
        .map_err(|e| format!("{} is not JSON: {e}", file.display()))?;
    if listed["version"].as_str() != Some(version) {
        return Err(format!(
            "{} names version {}, not {version}",
            file.display(),
            listed["version"]
        ));
    }
    let date = std::process::Command::new("date")
        .args(["-u", "+%Y-%m-%dT%H:%M:%SZ"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "undated".into());
    let comment = format!("ldx {version} {date}");
    let sig = minisign::sign(None, &sk, std::io::Cursor::new(&data), Some(&comment), None)
        .map_err(|e| e.to_string())?
        .into_string();
    let out = PathBuf::from(format!("{}.minisig", file.display()));
    std::fs::write(&out, sig).map_err(|e| format!("writing {}: {e}", out.display()))?;
    println!("signed {} ({comment})", file.display());
    Ok(())
}

fn verify(file: &Path, version: &str, env: &str) -> R {
    let keys = match env {
        "production" => ludix_cli::upgrade::PRODUCTION_KEYS,
        "dev" => ludix_cli::upgrade::DEV_KEYS,
        _ => return Err(format!("unknown environment {env:?}: production or dev")),
    };
    if keys.is_empty() {
        return Err(format!(
            "ldx has no {env} keys compiled in: no ldx could upgrade to this release"
        ));
    }
    let keys: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
    let data = std::fs::read(file).map_err(|e| format!("reading {}: {e}", file.display()))?;
    let sig_path = PathBuf::from(format!("{}.minisig", file.display()));
    let sig =
        std::fs::read(&sig_path).map_err(|e| format!("reading {}: {e}", sig_path.display()))?;
    let signed = ludix_cli::upgrade::verify(&keys, &data, &sig).map_err(|e| format!("{e:#}"))?;
    if signed != version {
        return Err(format!(
            "the signature names ldx {signed}, the list {version}"
        ));
    }
    println!(
        "{} verifies against ldx's {env} keys (ldx {signed})",
        file.display()
    );
    Ok(())
}
