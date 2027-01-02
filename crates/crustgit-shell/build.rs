//! CrustGit Shell Extension ビルドスクリプト。
//!
//! Windows ビルド時にコンテキストメニュー用アイコン (`common/assets/crustgit.ico`) を DLL リソース ID `1` として埋め込みます。

fn read_file_version_build() -> u16 {
    let Ok(content) = std::fs::read_to_string("../../Cargo.toml") else {
        return 0;
    };
    let mut in_section = false;
    for raw_line in content.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_section = line == "[workspace.metadata.crustgit]";
            continue;
        }
        if in_section {
            if let Some((key, val)) = line.split_once('=') {
                if key.trim() == "file_version_build" {
                    return val.trim().parse::<u16>().unwrap_or(0);
                }
            }
        }
    }
    0
}

fn main() {
    println!("cargo:rerun-if-changed=../common/assets/crustgit.ico");
    println!("cargo:rerun-if-changed=../../Cargo.toml");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rustc-link-arg=/ignore:4099");
        let major: u64 = std::env::var("CARGO_PKG_VERSION_MAJOR")
            .unwrap_or_else(|_| "0".into())
            .parse()
            .expect("Invalid CARGO_PKG_VERSION_MAJOR");
        let minor: u64 = std::env::var("CARGO_PKG_VERSION_MINOR")
            .unwrap_or_else(|_| "0".into())
            .parse()
            .expect("Invalid CARGO_PKG_VERSION_MINOR");
        let patch: u64 = std::env::var("CARGO_PKG_VERSION_PATCH")
            .unwrap_or_else(|_| "0".into())
            .parse()
            .expect("Invalid CARGO_PKG_VERSION_PATCH");
        let pkg_version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
        let build = read_file_version_build();
        let file_version = (major << 48) | (minor << 32) | (patch << 16) | (build as u64);

        let mut res = winresource::WindowsResource::new();
        res.set_version_info(winresource::VersionInfo::FILEVERSION, file_version);
        res.set("FileVersion", &format!("{major}.{minor}.{patch}.{build}"));
        res.set("ProductVersion", &pkg_version);
        res.set_icon_with_id("../common/assets/crustgit.ico", "1");
        res.compile()
            .expect("Failed to embed shell extension icon resource");
    }
}
