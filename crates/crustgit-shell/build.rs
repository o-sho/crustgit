//! CrustGit Shell Extension ビルドスクリプト。
//!
//! Windows ビルド時にコンテキストメニュー用アイコン (`common/assets/crustgit.ico`) を DLL リソース ID `1` として埋め込みます。

fn main() {
    println!("cargo:rerun-if-changed=../common/assets/crustgit.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rustc-link-arg=/ignore:4099");
    }
    #[cfg(target_os = "windows")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon_with_id("../common/assets/crustgit.ico", "1");
        if let Err(e) = res.compile() {
            println!("cargo:warning=Failed to embed shell extension icon: {e}");
        }
    }
}
