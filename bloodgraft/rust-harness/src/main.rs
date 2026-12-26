use std::io::{Read as _, Write as _};
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(String::as_str).unwrap_or("scan");
    match mode {
        "scan" => scan(&args[2], &args[3], &args[4]),
        "dump" => dump(&args[2]),
        "overlaps" => overlaps(&args[2], &args[3], &args[4], &args[5]),
        "defslist" => defslist(&args[2], &args[3]),
        _ => panic!("usage: symbols-harness scan <old-root> <new-root> <list> | dump <path> | overlaps <old> <a> <b> <list>"),
    }
}

fn scan(old_root: &str, new_root: &str, list: &str) {
    let mut buf = String::new();
    std::fs::File::open(list).unwrap().read_to_string(&mut buf).unwrap();
    let mut out = std::io::BufWriter::new(std::io::stdout());
    for rel in buf.lines() {
        if rel.is_empty() {
            continue;
        }
        let old = std::fs::read(Path::new(old_root).join(rel)).ok();
        let new = std::fs::read(Path::new(new_root).join(rel)).ok();
        let changed = graft_radar::symbols::changed_symbols(Path::new(rel), old.as_deref(), new.as_deref());
        match changed {
            None => writeln!(out, "{rel}\tNONE").unwrap(),
            Some(set) => {
                let names: Vec<String> = set.into_iter().collect();
                writeln!(out, "{rel}\t{}", names.join(",")).unwrap();
            }
        }
    }
}

fn dump(path: &str) {
    let src = std::fs::read(path).unwrap();
    let lang = graft_radar::symbols::Lang::of(Path::new(path)).unwrap();
    // definitions() is not public-reachable? it is public.
    let defs = graft_radar::symbols::definitions(lang, &src);
    match defs {
        None => println!("NONE"),
        Some(map) => {
            for (k, v) in map {
                println!("{k}\t{}", v.replace('\n', "\\n"));
            }
        }
    }
}

fn overlaps(old_root: &str, a_root: &str, b_root: &str, list: &str) {
    let mut buf = String::new();
    std::fs::File::open(list).unwrap().read_to_string(&mut buf).unwrap();
    let mut ga = graft_radar::GraftChanges { graft: "a".into(), base: "b".into(), files: Vec::new() };
    let mut gb = graft_radar::GraftChanges { graft: "b".into(), base: "b".into(), files: Vec::new() };
    for rel in buf.lines() {
        if rel.is_empty() { continue; }
        let old = std::fs::read(Path::new(old_root).join(rel)).ok();
        let na = std::fs::read(Path::new(a_root).join(rel)).ok();
        let nb = std::fs::read(Path::new(b_root).join(rel)).ok();
        ga.files.push(graft_radar::FileChange { path: rel.into(), old: old.clone(), new: na });
        gb.files.push(graft_radar::FileChange { path: rel.into(), old, new: nb });
    }
    let out = graft_radar::overlaps(&[ga, gb]);
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let mut j = String::from("{\"overlaps\":[");
    for (i, o) in out.iter().enumerate() {
        if i > 0 { j.push(','); }
        j.push_str(&format!("{{\"level\":\"{}\",\"grafts\":[\"{}\",\"{}\"],\"path\":\"{}\",\"symbols\":[",
            o.level.as_str(), esc(&o.grafts[0]), esc(&o.grafts[1]), esc(o.path.to_str().unwrap())));
        for (k, s) in o.symbols.iter().enumerate() {
            if k > 0 { j.push(','); }
            j.push_str(&format!("\"{}\"", esc(s)));
        }
        j.push_str("]}");
    }
    j.push_str("]}");
    println!("{j}");
}

fn defslist(root: &str, list: &str) {
    let mut buf = String::new();
    std::fs::File::open(list).unwrap().read_to_string(&mut buf).unwrap();
    let mut out = std::io::BufWriter::new(std::io::stdout());
    for rel in buf.lines() {
        if rel.is_empty() { continue; }
        let path = Path::new(rel);
        let Some(lang) = graft_radar::symbols::Lang::of(path) else { continue };
        let src = std::fs::read(Path::new(root).join(rel)).unwrap();
        match graft_radar::symbols::definitions(lang, &src) {
            None => writeln!(out, "{rel}\tNONE").unwrap(),
            Some(map) => {
                for (k, v) in map {
                    writeln!(out, "{rel}\t{k}\t{}", v.replace('\n', "\\n")).unwrap();
                }
            }
        }
    }
}
