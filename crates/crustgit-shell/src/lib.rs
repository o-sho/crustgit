//! CrustGit Windows シェル拡張 DLL クレート。
//! 
//! エクスプローラーのコンテキストメニュー拡張（COM DLL）として機能し、
//! 右クリックされたアイテムやフォルダ背景の Git リポジトリ状態を判定して
//! メニュー構造を動的に構築し、`crustgit.exe` を起動します。

pub mod menu;
pub mod repo;

#[cfg(windows)]
mod com;
#[cfg(windows)]
mod icon;

