//! Release tool for the SMP owner: builds version archives and the signed release index that
//! SMP Launcher downloads versions from (see versions.rs and README, "SMP versions").
//!
//!   smp-release pack    FOLDER OUT.zip                    archive a version bundle (needs smp-version.json)
//!   smp-release add     releases.json ARCHIVE.zip URL      add or replace that version in the index
//!   smp-release remove  releases.json VERSION              take a version out (for example a vulnerability)
//!   smp-release sign    releases.json SEED                 write releases.json.sig
//!   smp-release verify  releases.json PUBLIC_KEY_HEX       verify the signed publication
//!   smp-release launcher SMP.exe VERSION URL SEED launcher.json [NOTES.json]   signed update feed for the launcher
//!   smp-release key     SEED                               print the public key to build into the launcher
//!
//! SEED is a file with 64 hex characters (32 random bytes), for example from
//! `openssl rand -hex 32`. Keep it off the server and out of Git.
#![allow(dead_code)]

#[path = "../i18n.rs"]
#[allow(dead_code)]
mod i18n;
#[path = "../updates.rs"]
mod updates;
#[path = "../versions.rs"]
mod versions;

use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use versions::{hex, unhex, IndexFile, Manifest, Release, Version, MANIFEST};

fn seed(path: &str) -> Result<SigningKey, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let bytes: [u8; 32] = unhex(&text).and_then(|b| b.try_into().ok()).ok_or(format!("{path}: expected 64 hex characters"))?;
    Ok(SigningKey::from_bytes(&bytes))
}

fn manifest_of_zip(path: &str) -> Result<Manifest, String> {
    let mut zip = zip::ZipArchive::new(fs::File::open(path).map_err(|e| format!("{path}: {e}"))?).map_err(|e| format!("{path}: {e}"))?;
    let mut text = String::new();
    zip.by_name(MANIFEST).map_err(|_| format!("{path}: no {MANIFEST}"))?.read_to_string(&mut text).map_err(|e| e.to_string())?;
    let m: Manifest = serde_json::from_str(&text).map_err(|e| format!("{MANIFEST}: {e}"))?;
    Version::parse(&m.version).ok_or(format!("{MANIFEST}: bad version {}", m.version))?;
    if m.service.is_empty() || zip.by_name(&m.service[0]).is_err() {
        return Err(format!("{MANIFEST}: the service {:?} is not in the archive", m.service.first()));
    }
    Ok(m)
}

fn load(path: &str) -> Result<IndexFile, String> {
    if !Path::new(path).exists() {
        return Ok(IndexFile { format: 1, releases: Vec::new() });
    }
    serde_json::from_slice(&fs::read(path).map_err(|e| format!("{path}: {e}"))?).map_err(|e| format!("{path}: {e}"))
}

fn save(path: &str, mut index: IndexFile) -> Result<(), String> {
    index.releases.sort_by_key(|r| std::cmp::Reverse(Version::parse(&r.version)));
    let text = serde_json::to_string_pretty(&index).map_err(|e| e.to_string())? + "\n";
    fs::write(path, text).map_err(|e| format!("{path}: {e}"))?;
    let _ = fs::remove_file(format!("{path}.sig")); // the old signature no longer matches
    eprintln!("{path}: {} release(s); sign it again", index.releases.len());
    Ok(())
}

fn pack(folder: &str, out: &str) -> Result<(), String> {
    let root = Path::new(folder);
    let m: Manifest = serde_json::from_slice(&fs::read(root.join(MANIFEST)).map_err(|_| format!("{folder}: no {MANIFEST}"))?)
        .map_err(|e| format!("{MANIFEST}: {e}"))?;
    Version::parse(&m.version).ok_or(format!("{MANIFEST}: bad version {}", m.version))?;
    let mut zip = zip::ZipWriter::new(fs::File::create(out).map_err(|e| format!("{out}: {e}"))?);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
    let mut stack = vec![root.to_path_buf()];
    let mut files = 0;
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let name = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            zip.start_file(name, opts).map_err(|e| e.to_string())?;
            io::copy(&mut fs::File::open(&path).map_err(|e| e.to_string())?, &mut zip).map_err(|e| e.to_string())?;
            files += 1;
        }
    }
    zip.finish().map_err(|e| e.to_string())?;
    manifest_of_zip(out)?;
    eprintln!("{out}: SMP {} ({files} files)", m.version);
    Ok(())
}

fn add(index_path: &str, archive: &str, url: &str) -> Result<(), String> {
    let m = manifest_of_zip(archive)?;
    let mut hash = Sha256::new();
    let mut file = fs::File::open(archive).map_err(|e| e.to_string())?;
    let size = io::copy(&mut file, &mut hash).map_err(|e| e.to_string())?;
    let mut index = load(index_path)?;
    index.releases.retain(|r| r.version != m.version);
    index.releases.push(Release { version: m.version.clone(), url: url.to_string(), sha256: hex(&hash.finalize()), size });
    save(index_path, index)
}

fn remove(index_path: &str, version: &str) -> Result<(), String> {
    let mut index = load(index_path)?;
    let before = index.releases.len();
    index.releases.retain(|r| r.version != version);
    if index.releases.len() == before {
        return Err(format!("{index_path}: no version {version}"));
    }
    save(index_path, index)
}

fn sign(index_path: &str, seed_path: &str) -> Result<(), String> {
    let json = fs::read(index_path).map_err(|e| format!("{index_path}: {e}"))?;
    versions::Index::parse(&json)?;
    let key = seed(seed_path)?;
    let sig_path = format!("{index_path}.sig");
    fs::write(&sig_path, hex(&key.sign(&json).to_bytes()) + "\n").map_err(|e| format!("{sig_path}: {e}"))?;
    eprintln!("{sig_path}: signed with {}", hex(key.verifying_key().as_bytes()));
    Ok(())
}

fn verify(index_path: &str, public_key: &str) -> Result<(), String> {
    let json = fs::read(index_path).map_err(|e| e.to_string())?;
    let signature = fs::read_to_string(format!("{index_path}.sig")).map_err(|e| e.to_string())?;
    let key = versions::key(public_key).ok_or("invalid Ed25519 public key")?;
    let verified = versions::Index::verify(&json, &signature, &[key])?;
    let file: IndexFile = serde_json::from_slice(&json).map_err(|e| e.to_string())?;
    if verified.releases.len() != file.releases.len() {
        return Err("duplicate or invalid release in signed index".into());
    }
    Ok(())
}

/// `launcher.json` + `.sig` for updates of SMP.exe itself. NOTES.json: {"ru": "...", "en": "..."}.
fn launcher(exe: &str, version: &str, url: &str, seed_path: &str, out: &str, notes: Option<&str>) -> Result<(), String> {
    let mut file = fs::File::open(exe).map_err(|e| format!("{exe}: {e}"))?;
    let mut hash = Sha256::new();
    let size = io::copy(&mut file, &mut hash).map_err(|e| format!("{exe}: {e}"))?;
    let notes = match notes {
        Some(p) => serde_json::from_slice(&fs::read(p).map_err(|e| format!("{p}: {e}"))?).map_err(|e| format!("{p}: {e}"))?,
        None => updates::Notes::default(),
    };
    let feed = updates::Feed { kind: updates::KIND.into(), format: 1, version: version.into(), url: url.into(), sha256: hex(&hash.finalize()), size, notes };
    let json = serde_json::to_string_pretty(&feed).map_err(|e| e.to_string())? + "\n";
    updates::Feed::parse(json.as_bytes())?;
    let key = seed(seed_path)?;
    fs::write(out, &json).map_err(|e| format!("{out}: {e}"))?;
    fs::write(format!("{out}.sig"), hex(&key.sign(json.as_bytes()).to_bytes()) + "\n").map_err(|e| format!("{out}.sig: {e}"))?;
    eprintln!("{out}: launcher {version}, signed with {}", hex(key.verifying_key().as_bytes()));
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match a.as_slice() {
        ["pack", folder, out] => pack(folder, out),
        ["add", index, archive, url] => add(index, archive, url),
        ["remove", index, version] => remove(index, version),
        ["sign", index, seed_path] => sign(index, seed_path),
        ["verify", index, public_key] => verify(index, public_key),
        ["launcher", exe, version, url, seed_path, out] => launcher(exe, version, url, seed_path, out, None),
        ["launcher", exe, version, url, seed_path, out, notes] => launcher(exe, version, url, seed_path, out, Some(notes)),
        ["key", seed_path] => seed(seed_path).map(|k| {
            let _ = writeln!(io::stdout(), "{}", hex(k.verifying_key().as_bytes()));
        }),
        _ => Err("usage: smp-release pack FOLDER OUT.zip | add releases.json ARCHIVE URL | remove releases.json VERSION | sign releases.json SEED | verify releases.json PUBLIC_KEY_HEX | launcher SMP.exe VERSION URL SEED launcher.json [NOTES.json] | key SEED".into()),
    };
    if let Err(e) = result {
        eprintln!("smp-release: {e}");
        std::process::exit(1);
    }
}
