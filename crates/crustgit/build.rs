//! CrustGit ビルドスクリプト。
//!
//! Windows ビルド時にアプリケーションアイコン (`common/assets/crustgit.ico`) を実行ファイルへ埋め込みます。

fn main() {
    println!("cargo:rerun-if-changed=../common/assets/crustgit.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rustc-link-arg=/ignore:4099");
    }
    #[cfg(target_os = "windows")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../common/assets/crustgit.ico");
        if let Err(e) = res.compile() {
            println!("cargo:warning=Failed to embed Windows icon: {e}");
        }
    }
}
