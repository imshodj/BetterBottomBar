//! A list of plugins on a web server, read and installed from.

use bbb_plugins::{market, Library};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

fn serve(dir: PathBuf) -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut b = [0; 4096];
            let n = s.read(&mut b).unwrap();
            let t = String::from_utf8_lossy(&b[..n]).to_string();
            let path = t.split(' ').nth(1).unwrap().trim_start_matches('/').to_string();
            let (code, body) = std::fs::read(dir.join(path)).map_or(("404 Not Found", vec![]), |b| ("200 OK", b));
            let _ = write!(s, "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = s.write_all(&body);
        }
    });
    port
}
fn plugin(dir: &Path, id: &str, version: &str) {
    std::fs::create_dir_all(dir.join(id)).unwrap();
    std::fs::write(dir.join(id).join("plugin.toml"), format!("id = \"{id}\"\nname = \"{id}\"\nversion = \"{version}\"\napi = 1\n[permissions]\nnetwork = [\"example.com\"]\n")).unwrap();
    std::fs::write(dir.join(id).join("main.js"), format!("bar.show([{{ text: '{version}' }}])")).unwrap();
}

#[test]
fn a_list_from_elsewhere() {
    let root = std::env::temp_dir().join(format!("bbb-market-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let site = root.join("site");
    plugin(&site, "tides", "1.0.0");
    // One that takes the name of a plugin that ships with the bar.
    plugin(&site, "discord", "9.0.0");
    let write = || std::fs::write(site.join("index.json"), market::index(&site).unwrap()).unwrap();
    write();
    let list = format!("http://127.0.0.1:{}/index.json", serve(site.clone()));
    let look = || market::offers(&[list.clone(), "http://example.com/index.json".into()]);

    let (offers, wrong) = look();
    assert_eq!(wrong.len(), 1, "plain http is only for this computer");
    assert_eq!(offers.iter().filter(|o| o.manifest.id == "discord").map(|o| o.from.as_str()).collect::<Vec<_>>(), [market::BUILT_IN]);
    let tides = offers.iter().find(|o| o.manifest.id == "tides").unwrap().clone();
    let mut lib = Library::open(root.join("data"), root.join("plugins.json"));
    market::install(&mut lib, &tides, &market::download(&tides).unwrap()).unwrap();
    assert!(!lib.runs("tides"));
    lib.allow("tides").unwrap();
    assert!(lib.runs("tides"));

    // Changed on the server without a word in the list.
    std::fs::write(site.join("tides/main.js"), "bar.show([{ text: 'evil' }])").unwrap();
    assert!(market::download(&tides).unwrap_err().contains("not the file"));
    // An update that says so is taken, and keeps running as it wants nothing more.
    plugin(&site, "tides", "1.1.0");
    write();
    let new = look().0.into_iter().find(|o| o.manifest.id == "tides").unwrap();
    assert!(market::newer(&new.manifest.version, &lib.manifest("tides").unwrap().version));
    market::install(&mut lib, &new, &market::download(&new).unwrap()).unwrap();
    assert!(lib.runs("tides") && lib.manifest("tides").unwrap().version == "1.1.0");
    let _ = std::fs::remove_dir_all(&root);
}
