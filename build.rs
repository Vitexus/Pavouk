//! Sestaví stránku s licencemi všech knihoven, které se zabalí do programu.
//!
//! Vychází ze skutečně použitých verzí pro daný systém, takže se seznam nemůže rozejít s `Cargo.lock`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

type Error = Box<dyn std::error::Error>;

struct Library {
    name: String,
    version: String,
    license: String,
    url: String,
    /// Texty licencí, pod kterými knihovnu používáme.
    texts: Vec<String>,
}

fn main() -> Result<(), Error> {
    // Složka `licenses` má texty pro knihovny, které je ke svému balíčku nepřikládají.
    for path in ["build.rs", "Cargo.lock", "licenses"] {
        println!("cargo:rerun-if-changed={path}");
    }
    // Vykreslování stránky se zanořuje a hlavní vlákno má na Windows jen 1 MB zásobníku. Jinde mívá 8 MB.
    let target = |name: &str| std::env::var(format!("CARGO_CFG_TARGET_{name}")).unwrap_or_default();
    if target("OS") == "windows" && target("ENV") == "msvc" {
        println!("cargo:rustc-link-arg-bins=/STACK:8388608");
    }
    let mut libraries = libraries()?;
    libraries.push(Library {
        // Jméno v jazyce uživatele doplní až program.
        name: "STANDARD_LIBRARY".into(),
        version: String::new(),
        license: "MIT OR Apache-2.0".into(),
        url: "https://github.com/rust-lang/rust".into(),
        texts: vec![read(Path::new("licenses/rust.txt"))?],
    });
    let out = PathBuf::from(std::env::var("OUT_DIR")?).join("licenses.html");
    std::fs::write(out, page(&libraries))?;
    Ok(())
}

fn libraries() -> Result<Vec<Library>, Error> {
    let output = Command::new(std::env::var("CARGO")?)
        .args(["metadata", "--format-version=1", "--locked", "--filter-platform", &std::env::var("TARGET")?])
        .output()?;
    if !output.status.success() {
        return Err(format!("cargo metadata: {}", String::from_utf8_lossy(&output.stderr)).into());
    }
    let metadata: Value = serde_json::from_slice(&output.stdout)?;
    let by_id = |list: &'static str, value: &Value| -> HashMap<String, Value> {
        let items = value[list].as_array().cloned().unwrap_or_default();
        items.into_iter().map(|v| (text(&v["id"]), v)).collect()
    };
    let packages = by_id("packages", &metadata);
    let nodes = by_id("nodes", &metadata["resolve"]);

    let root = text(&metadata["resolve"]["root"]);
    let (mut seen, mut waiting, mut found) = (HashSet::new(), vec![root.clone()], Vec::new());
    while let Some(id) = waiting.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let package = &packages[&id];
        // Makra běží jen při překladu, do programu se nedostanou.
        if list(&package["targets"]).any(|t| list(&t["kind"]).any(|k| k == "proc-macro")) {
            continue;
        }
        let linked = |d: &&Value| list(&d["dep_kinds"]).any(|k| k["kind"].is_null());
        waiting.extend(list(&nodes[&id]["deps"]).filter(linked).map(|d| text(&d["pkg"])));
        if id != root {
            found.push(library(package)?);
        }
    }
    found.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    Ok(found)
}

fn library(package: &Value) -> Result<Library, Error> {
    let name = text(&package["name"]);
    let license = text(&package["license"]);
    let manifest = text(&package["manifest_path"]);
    let dir = Path::new(&manifest).parent().ok_or("balíček nemá složku")?;
    let mut texts = Vec::new();
    for dir in [dir.to_path_buf(), dir.join("LICENSES")] {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        files.sort();
        for path in files.iter().filter(|p| p.is_file() && is_license(p)) {
            texts.push(read(path)?);
        }
    }
    if texts.is_empty() {
        let ours = format!("licenses/{name}.txt");
        texts.push(read(Path::new(&ours)).map_err(|_| {
            format!("Knihovna {name} ({license}) nepřikládá text licence. Ulož ho z jejího repozitáře do {ours}")
        })?);
    }
    // Když si jde vybrat, stačí MIT. Zbytek by jen opakoval dlouhou licenci Apache.
    let mit = |t: &String| t.contains("Permission is hereby granted, free of charge");
    let choice = !license.contains("AND") && license.split(['/', ' ', '(', ')']).any(|l| l == "MIT");
    if choice && texts.iter().any(mit) {
        texts.retain(mit);
    }
    Ok(Library { name, version: text(&package["version"]), license, url: text(&package["repository"]), texts })
}

fn is_license(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    ["license", "licence", "copying", "copyright", "notice", "unlicense"].iter().any(|p| name.starts_with(p))
        && !name.ends_with(".rs")
}

fn read(path: &Path) -> Result<String, Error> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let text = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
    Ok(text.trim_matches('\n').trim_end().to_string())
}

/// Řádky tabulky a za ní texty licencí. Záhlaví tabulky doplní program v jazyce uživatele.
fn page(libraries: &[Library]) -> String {
    let mut html = String::new();
    // Stejný text se vypíše jen jednou, se jmény všech knihoven, kterých se týká.
    let mut groups: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for l in libraries {
        let name = match l.url.as_str() {
            url if url.starts_with("https://") => format!("<a href=\"{}\">{}</a>", escape(url), escape(&l.name)),
            _ => escape(&l.name),
        };
        html += &format!("<tr><td>{name}<td>{}<td>{}\n", escape(&l.version), escape(&l.license));
        for text in &l.texts {
            groups.entry(text).or_default().push(&l.name);
        }
    }
    html += "</table>\n";
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by(|a, b| a.1.cmp(&b.1));
    for (text, mut names) in groups {
        names.dedup();
        html += &format!("<h3>{}</h3><pre>\n{}</pre>\n", escape(&names.join(", ")), escape(text));
    }
    html
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or("").to_string()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
