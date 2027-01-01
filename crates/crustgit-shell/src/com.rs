//! Windows COM コンテキストメニューハンドラーの実装。
//!
//! `IShellExtInit` および `IContextMenu` インターフェースを実装し、
//! エクスプローラーのコンテキストメニュー表示およびコマンド実行を処理します。

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use windows::Win32::Foundation::{
    BOOL, CLASS_E_CLASSNOTAVAILABLE, E_FAIL, E_INVALIDARG, E_NOTIMPL, HINSTANCE, HMODULE, S_FALSE,
    S_OK,
};
use windows::Win32::Graphics::Gdi::{DeleteObject, HBITMAP};
use windows::Win32::System::Com::{
    DVASPECT_CONTENT, FORMATETC, IClassFactory, IClassFactory_Impl, IDataObject, STGMEDIUM,
    TYMED_HGLOBAL,
};
use windows::Win32::System::LibraryLoader::{DisableThreadLibraryCalls, GetModuleFileNameW};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{CF_HDROP, ReleaseStgMedium};
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    CMF_DEFAULTONLY, CMINVOKECOMMANDINFO, CMINVOKECOMMANDINFOEX, DragQueryFileW, GPFIDL_DEFAULT,
    HDROP, IContextMenu, IContextMenu_Impl, IShellExtInit, IShellExtInit_Impl, SEE_MASK_UNICODE,
    SHGetPathFromIDListEx, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreatePopupMenu, DestroyMenu, HMENU, InsertMenuItemW, InsertMenuW, MENU_ITEM_MASK,
    MENUITEMINFOW, MF_BYPOSITION, MF_SEPARATOR, MIIM_BITMAP, MIIM_ID, MIIM_STRING, RemoveMenu,
    SW_SHOWNORMAL,
};
use windows::core::{Error, GUID, HRESULT, Interface, PCWSTR, PSTR, implement, w};

use crate::icon::IconRenderer;
use crate::menu::{BuiltMenu, CrustAction, MenuEntry, build_menu, format_cli_args_wide};

use crustgit_common::icons;

/// CrustGit コンテキストメニューハンドラーの CLSID `{7E4A9D3B-8F2C-4E1A-9B6D-3C5E7F1A2D8E}`
/// 各メニューアクションに対応する Codicons アイコンコードポイントを返します。
fn action_icon(action: CrustAction) -> char {
    match action {
        CrustAction::Clone => icons::CLONE,
        CrustAction::Init => icons::REPO,
        CrustAction::BranchTag => icons::GIT_BRANCH,
        CrustAction::Fetch => icons::CLOUD_DOWNLOAD,
        CrustAction::Pull => icons::DOWNLOAD,
        CrustAction::Push => icons::CLOUD_UPLOAD,
        CrustAction::Cleanup => icons::CLEANUP,
        CrustAction::Changes => icons::GIT_BRANCH_STAGED_CHANGES,
        CrustAction::Submodules => icons::SUBMODULES,
        CrustAction::SparseCheckout => icons::SPARSE_CHECKOUT,
        CrustAction::Logs => icons::LOG,
        CrustAction::GitConfig => icons::GIT_CONFIG,
        CrustAction::Settings => icons::SETTINGS,
        CrustAction::About => icons::INFO,
        CrustAction::Blame => icons::BLAME,
        CrustAction::Rename => icons::PENCIL,
    }
}

pub const CLSID_CRUSTGIT_SHELL: GUID = GUID::from_u128(0x7E4A9D3B_8F2C_4E1A_9B6D_3C5E7F1A2D8E);

static DLL_REF_COUNT: AtomicU32 = AtomicU32::new(0);
static MODULE_HANDLE: AtomicIsize = AtomicIsize::new(0);

/// DLL エントリポイント。モジュールハンドルの保存とスレッド呼び出し通知の無効化を行います。
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub extern "system" fn DllMain(
    hinst_dll: HINSTANCE,
    fdw_reason: u32,
    _lpv_reserved: *const core::ffi::c_void,
) -> BOOL {
    if fdw_reason == DLL_PROCESS_ATTACH {
        MODULE_HANDLE.store(hinst_dll.0 as isize, Ordering::Relaxed);
        unsafe {
            let _ = DisableThreadLibraryCalls(HMODULE(hinst_dll.0));
        }
    }
    BOOL(1)
}

/// COM サーバーがアンロード可能かを判定します（参照カウントが0の場合に `S_OK`）。
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub unsafe extern "system" fn DllCanUnloadNow() -> HRESULT {
    if DLL_REF_COUNT.load(Ordering::Acquire) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

/// 指定された CLSID に対応するクラスファクトリインスタンスを取得します。
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub unsafe extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut core::ffi::c_void,
) -> HRESULT {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if ppv.is_null() {
            return E_INVALIDARG;
        }
        unsafe {
            *ppv = core::ptr::null_mut();
        }

        if rclsid.is_null() || riid.is_null() {
            return E_INVALIDARG;
        }

        if unsafe { *rclsid } != CLSID_CRUSTGIT_SHELL {
            return CLASS_E_CLASSNOTAVAILABLE;
        }

        let factory: IClassFactory = CrustGitClassFactory::new().into();
        unsafe { factory.query(riid, ppv) }
    }))
    .unwrap_or(E_FAIL)
}

/// CrustGit COM クラスファクトリ構造体。
#[implement(IClassFactory)]
struct CrustGitClassFactory;

impl CrustGitClassFactory {
    /// クラスファクトリを生成し DLL 参照カウントをインクリメントします。
    fn new() -> Self {
        DLL_REF_COUNT.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for CrustGitClassFactory {
    fn drop(&mut self) {
        DLL_REF_COUNT.fetch_sub(1, Ordering::AcqRel);
    }
}

impl IClassFactory_Impl for CrustGitClassFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Option<&windows::core::IUnknown>,
        riid: *const GUID,
        ppvobject: *mut *mut core::ffi::c_void,
    ) -> windows::core::Result<()> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if ppvobject.is_null() {
                return Err(Error::from(E_INVALIDARG));
            }
            unsafe {
                *ppvobject = core::ptr::null_mut();
            }
            if riid.is_null() {
                return Err(Error::from(E_INVALIDARG));
            }
            if punkouter.is_some() {
                return Err(Error::from(
                    windows::Win32::Foundation::CLASS_E_NOAGGREGATION,
                ));
            }

            let ext: IShellExtInit = CrustGitShellExt::new().into();
            let hr = unsafe { ext.query(riid, ppvobject) };
            if hr.is_ok() {
                Ok(())
            } else {
                Err(Error::from(hr))
            }
        }))
        .unwrap_or_else(|_| Err(Error::from(E_FAIL)))
    }

    fn LockServer(&self, flock: BOOL) -> windows::core::Result<()> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if flock.as_bool() {
                DLL_REF_COUNT.fetch_add(1, Ordering::AcqRel);
            } else {
                let _ = DLL_REF_COUNT.try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                    count.checked_sub(1)
                });
            }
            Ok(())
        }))
        .unwrap_or_else(|_| Err(Error::from(E_FAIL)))
    }
}

/// エクスプローラーの右クリックメニュー拡張を実現する COM オブジェクト本体。
///
/// `IShellExtInit` で選択対象からメニュー構成を構築し、`IContextMenu` で
/// メニュー項目の挿入（アイコン付き）およびコマンド実行を行います。
#[implement(IShellExtInit, IContextMenu)]
struct CrustGitShellExt {
    /// `Initialize` で構築されたメニュー構造と対象パス情報。
    built_menu: Mutex<Option<BuiltMenu>>,
    /// メニュー項目に設定した `HBITMAP` ハンドル一覧（`Drop` 時に一括解放）。
    bitmaps: Mutex<Vec<HBITMAP>>,
}

impl CrustGitShellExt {
    /// 新しい `CrustGitShellExt` インスタンスを生成し、DLL 参照カウントをインクリメントします。
    fn new() -> Self {
        DLL_REF_COUNT.fetch_add(1, Ordering::AcqRel);
        Self {
            built_menu: Mutex::new(None),
            bitmaps: Mutex::new(Vec::new()),
        }
    }
    /// 保持しているすべての `HBITMAP` を `DeleteObject` で解放します。
    fn clear_bitmaps(&self) {
        let drained: Vec<HBITMAP> = self
            .bitmaps
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .drain(..)
            .collect();
        for hbmp in drained {
            if !hbmp.is_invalid() {
                unsafe {
                    let _ = DeleteObject(hbmp);
                }
            }
        }
    }
}

impl Drop for CrustGitShellExt {
    /// メニュー描画用に生成したすべての `HBITMAP` を `DeleteObject` で解放し、
    /// DLL 参照カウントをデクリメントします。
    fn drop(&mut self) {
        self.clear_bitmaps();
        DLL_REF_COUNT.fetch_sub(1, Ordering::AcqRel);
    }
}

impl IShellExtInit_Impl for CrustGitShellExt_Impl {
    /// シェル拡張の初期化時に呼び出され、選択アイテムまたはフォルダ背景からメニューを構築します。
    fn Initialize(
        &self,
        pidlfolder: *const ITEMIDLIST,
        pdtobj: Option<&IDataObject>,
        _hkeyprogid: windows::Win32::System::Registry::HKEY,
    ) -> windows::core::Result<()> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // 1. DataObject（選択されたファイル・フォルダ）からのパス解決を試みる
            let mut resolved = pdtobj
                .and_then(extract_anchor_from_data_object)
                .map(|(path, is_dir, is_single_select)| (path, is_dir, false, is_single_select));

            // 2. 選択アイテムが無い場合（フォルダ背景の右クリック）は PIDL からフォルダパスを取得
            if resolved.is_none()
                && !pidlfolder.is_null()
                && let Some(dir_path) = extract_path_from_pidl(pidlfolder)
            {
                resolved = Some((dir_path, true, true, true));
            }

            // 3. 解決したパスとコンテキストからメニュー構造を組み立てて保持する
            let menu = resolved.and_then(|(path, is_dir, is_background, is_single_select)| {
                build_menu(&path, is_dir, is_background, is_single_select)
            });
            *self.built_menu.lock().unwrap_or_else(|e| e.into_inner()) = menu;
            Ok(())
        }))
        .unwrap_or_else(|_| Err(E_FAIL.into()))
    }
}

impl IContextMenu_Impl for CrustGitShellExt_Impl {
    /// コンテキストメニューに `"CrustGit"` サブメニューおよび各アクション項目を挿入します。
    fn QueryContextMenu(
        &self,
        hmenu: HMENU,
        indexmenu: u32,
        idcmdfirst: u32,
        idcmdlast: u32,
        uflags: u32,
    ) -> windows::core::Result<()> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if (uflags & CMF_DEFAULTONLY) != 0 {
                return Ok(());
            }

            let built = self
                .built_menu
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let Some(built) = built else {
                return Ok(());
            };
            if built.entries.is_empty() {
                return Ok(());
            }

            // 再呼び出し時に前回の GDI ビットマップが蓄積しないよう先に解放する
            self.clear_bitmaps();

            let Ok(h_submenu) = (unsafe { CreatePopupMenu() }) else {
                return Err(Error::from(E_FAIL));
            };

            // Direct2D / DirectWrite レンダラーを 1 回だけ初期化し、全メニュー項目で使い回す
            let icon_renderer = IconRenderer::new().ok();

            // サブメニューへ各エントリを順番に挿入
            // Win32 の InsertMenuItemW (fByPosition = true) は指定位置が現在の項目数以上なら
            // 自動的に末尾へ挿入されるため、途中エントリの挿入失敗があっても順序は崩れない。
            let mut max_id_offset: Option<u32> = None;
            for (pos, entry) in built.entries.iter().enumerate() {
                let pos_u32 = pos as u32;
                match entry {
                    // 状態警告ヘッダー（クリックで Changes を起動、アンバーの Codicons WARNING アイコンを付与）
                    MenuEntry::Warning { id_offset, label } => {
                        let Some(cmd_id) = idcmdfirst
                            .checked_add(*id_offset)
                            .filter(|&id| id <= idcmdlast)
                        else {
                            break;
                        };
                        let mut wide = to_wide_null(label);
                        let hbmp = icon_renderer
                            .as_ref()
                            .map(|r| r.render_icon(icons::WARNING, Some((0.96, 0.62, 0.04))))
                            .unwrap_or_default();
                        let has_bmp = !hbmp.is_invalid();
                        if has_bmp {
                            self.bitmaps
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .push(hbmp);
                        }
                        let mii = MENUITEMINFOW {
                            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                            fMask: MIIM_STRING
                                | MIIM_ID
                                | if has_bmp {
                                    MIIM_BITMAP
                                } else {
                                    MENU_ITEM_MASK(0)
                                },
                            wID: cmd_id,
                            dwTypeData: windows::core::PWSTR(wide.as_mut_ptr()),
                            hbmpItem: hbmp,
                            ..Default::default()
                        };
                        if unsafe { InsertMenuItemW(h_submenu, pos_u32, true, &mii) }.is_ok() {
                            max_id_offset =
                                Some(max_id_offset.map_or(*id_offset, |m| m.max(*id_offset)));
                        }
                    }
                    // セパレータ
                    MenuEntry::Separator => {
                        let _ = unsafe {
                            InsertMenuW(
                                h_submenu,
                                pos_u32,
                                MF_BYPOSITION | MF_SEPARATOR,
                                0,
                                PCWSTR::null(),
                            )
                        };
                    }
                    // アクション項目（カラー絵文字アイコンを HBITMAP として設定）
                    MenuEntry::Command {
                        id_offset,
                        label,
                        action,
                    } => {
                        let Some(cmd_id) = idcmdfirst
                            .checked_add(*id_offset)
                            .filter(|&id| id <= idcmdlast)
                        else {
                            break;
                        };
                        let mut wide = to_wide_null(label);
                        let hbmp = icon_renderer
                            .as_ref()
                            .map(|r| r.render_icon(action_icon(*action), None))
                            .unwrap_or_default();
                        let has_bmp = !hbmp.is_invalid();
                        if has_bmp {
                            // Drop 時に DeleteObject で解放するため保持する
                            self.bitmaps
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .push(hbmp);
                        }
                        let mii = MENUITEMINFOW {
                            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                            fMask: MIIM_STRING
                                | MIIM_ID
                                | if has_bmp {
                                    MIIM_BITMAP
                                } else {
                                    MENU_ITEM_MASK(0)
                                },
                            wID: cmd_id,
                            dwTypeData: windows::core::PWSTR(wide.as_mut_ptr()),
                            hbmpItem: hbmp,
                            ..Default::default()
                        };
                        if unsafe { InsertMenuItemW(h_submenu, pos_u32, true, &mii) }.is_ok() {
                            max_id_offset =
                                Some(max_id_offset.map_or(*id_offset, |m| m.max(*id_offset)));
                        }
                    }
                }
            }

            if max_id_offset.is_none() {
                unsafe {
                    let _ = DestroyMenu(h_submenu);
                }
                return Ok(());
            }

            // トップレベルの "CrustGit" サブメニュー項目を上下セパレータ付きで親メニューへ挿入
            let sep_inserted = unsafe {
                InsertMenuW(
                    hmenu,
                    indexmenu,
                    MF_BYPOSITION | MF_SEPARATOR,
                    0,
                    PCWSTR::null(),
                )
            }
            .is_ok();
            let submenu_pos = if sep_inserted {
                indexmenu.checked_add(1).unwrap_or(u32::MAX)
            } else {
                indexmenu
            };

            let hbmp = create_crustgit_menu_bitmap();
            let has_root_bmp = !hbmp.is_invalid();
            if has_root_bmp {
                // Drop 時に DeleteObject で解放するため保持する
                self.bitmaps
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(hbmp);
            }
            let mut title_wide: Vec<u16> = "CrustGit\0".encode_utf16().collect();
            let mii = MENUITEMINFOW {
                cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_STRING
                    | windows::Win32::UI::WindowsAndMessaging::MIIM_SUBMENU
                    | if has_root_bmp {
                        MIIM_BITMAP
                    } else {
                        MENU_ITEM_MASK(0)
                    },
                hSubMenu: h_submenu,
                dwTypeData: windows::core::PWSTR(title_wide.as_mut_ptr()),
                hbmpItem: hbmp,
                ..Default::default()
            };
            let ok = unsafe { InsertMenuItemW(hmenu, submenu_pos, true, &mii) };
            if ok.is_err() {
                unsafe {
                    let _ = DestroyMenu(h_submenu);
                    if sep_inserted {
                        let remove_pos = if indexmenu == u32::MAX {
                            let count =
                                windows::Win32::UI::WindowsAndMessaging::GetMenuItemCount(hmenu);
                            if count > 0 {
                                Some((count - 1) as u32)
                            } else {
                                None
                            }
                        } else {
                            Some(indexmenu)
                        };
                        if let Some(pos) = remove_pos {
                            let _ = RemoveMenu(hmenu, pos, MF_BYPOSITION);
                        }
                    }
                }
                return Err(Error::from(E_FAIL));
            }

            let _ = unsafe {
                InsertMenuW(
                    hmenu,
                    submenu_pos.checked_add(1).unwrap_or(u32::MAX),
                    MF_BYPOSITION | MF_SEPARATOR,
                    0,
                    PCWSTR::null(),
                )
            };

            let count = max_id_offset.map_or(0, |m| m + 1);
            if count == 0 {
                Ok(())
            } else {
                // IContextMenu_Impl は Err(Error) の HRESULT をそのまま返すため、
                // SEVERITY_SUCCESS(0) + count の HRESULT を返却する。
                Err(Error::from(make_success_hresult(count)))
            }
        }))
        .unwrap_or_else(|_| Err(E_FAIL.into()))
    }

    fn InvokeCommand(&self, pici: *const CMINVOKECOMMANDINFO) -> windows::core::Result<()> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if pici.is_null() {
                return Err(Error::from(E_INVALIDARG));
            }
            let cb_size = unsafe { (*pici).cbSize };
            if cb_size < std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32 {
                return Err(Error::from(E_INVALIDARG));
            }
            let ici = unsafe { &*pici };
            let is_unicode = cb_size >= std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32
                && (ici.fMask & SEE_MASK_UNICODE) != 0;
            // Windows Explorer は SEE_MASK_UNICODE 有効時でもオフセット実行時に lpVerb のみへ
            // 値を入れ lpVerbW を 0 にする経路があるため、verb_a != 0 を優先し 0 の場合のみ
            // verb_w へフォールバックする（lpVerbW のみに限定すると先頭メニューが誤爆する）。
            let verb_a = ici.lpVerb.0 as usize;
            let verb = if is_unicode {
                let ici_ex = unsafe { &*(pici as *const CMINVOKECOMMANDINFOEX) };
                let verb_w = ici_ex.lpVerbW.0 as usize;
                if (verb_w >> 16) != 0 || (verb_a >> 16) != 0 {
                    return Err(Error::from(E_INVALIDARG));
                }
                if verb_a != 0 { verb_a } else { verb_w }
            } else {
                if (verb_a >> 16) != 0 {
                    return Err(Error::from(E_INVALIDARG));
                }
                verb_a
            };
            let id_offset = (verb & 0xFFFF) as u32;

            let (action, working_dir, anchor_path) = {
                let built_ref = self.built_menu.lock().unwrap_or_else(|e| e.into_inner());
                let Some(built) = built_ref.as_ref() else {
                    return Err(Error::from(E_FAIL));
                };
                let Some(action) = built.find_action(id_offset) else {
                    return Err(Error::from(E_INVALIDARG));
                };
                (action, built.working_dir.clone(), built.anchor_path.clone())
            };

            let Some(exe_path) = resolve_crustgit_exe_path() else {
                return Err(Error::from(E_FAIL));
            };

            let exe_w = os_str_to_wide_null(exe_path.as_os_str());
            let args_w = format_cli_args_wide(action, &working_dir, &anchor_path);
            let dir_w = os_str_to_wide_null(working_dir.as_os_str());

            let result = unsafe {
                ShellExecuteW(
                    ici.hwnd,
                    w!("open"),
                    PCWSTR(exe_w.as_ptr()),
                    PCWSTR(args_w.as_ptr()),
                    PCWSTR(dir_w.as_ptr()),
                    SW_SHOWNORMAL,
                )
            };
            if (result.0 as isize) <= 32 {
                return Err(Error::from(E_FAIL));
            }

            Ok(())
        }))
        .unwrap_or_else(|_| Err(E_FAIL.into()))
    }

    fn GetCommandString(
        &self,
        _idcmd: usize,
        _utype: u32,
        _preserved: *const u32,
        _pszname: PSTR,
        _cchmax: u32,
    ) -> windows::core::Result<()> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Err(Error::from(E_NOTIMPL))))
            .unwrap_or_else(|_| Err(E_FAIL.into()))
    }
}

/// 成功系の HRESULT を作成します。
fn make_success_hresult(code: u32) -> HRESULT {
    HRESULT((code & 0xFFFF) as i32)
}

/// UTF-8 文字列をヌル終端 UTF-16 バッファに変換します。
fn to_wide_null(s: &str) -> Vec<u16> {
    os_str_to_wide_null(OsStr::new(s))
}

/// `OsStr` を `to_string_lossy()` を介さずヌル終端 UTF-16 バッファに変換します。
fn os_str_to_wide_null(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// `IDataObject` から選択されたアイテム（ファイルまたはフォルダ）のパス、フォルダ判定、単一選択判定を取得します。
fn extract_anchor_from_data_object(dtobj: &IDataObject) -> Option<(PathBuf, bool, bool)> {
    let format = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: core::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };

    let mut medium: STGMEDIUM = unsafe { dtobj.GetData(&format).ok()? };
    if medium.tymed != TYMED_HGLOBAL.0 as u32 {
        unsafe { ReleaseStgMedium(&mut medium) };
        return None;
    }
    let hglobal = unsafe { medium.u.hGlobal };
    let ptr = unsafe { GlobalLock(hglobal) };
    if ptr.is_null() {
        unsafe { ReleaseStgMedium(&mut medium) };
        return None;
    }

    let hdrop = HDROP(ptr);
    let count = unsafe { DragQueryFileW(hdrop, u32::MAX, None) };
    if count == 0 {
        unsafe {
            let _ = GlobalUnlock(hglobal);
            ReleaseStgMedium(&mut medium);
        }
        return None;
    }
    let is_single_select = count == 1;
    let len = unsafe { DragQueryFileW(hdrop, 0, None) };
    let path = if len > 0 {
        let mut buf = vec![0u16; (len + 1) as usize];
        let copied = unsafe { DragQueryFileW(hdrop, 0, Some(&mut buf)) };
        if copied > 0 {
            let os = OsString::from_wide(&buf[..copied as usize]);
            Some(PathBuf::from(os))
        } else {
            None
        }
    } else {
        None
    };

    unsafe {
        let _ = GlobalUnlock(hglobal);
        ReleaseStgMedium(&mut medium);
    }

    let path = path?;
    let is_dir = std::fs::metadata(&path)
        .map(|m| m.is_dir())
        .unwrap_or(false);
    Some((path, is_dir, is_single_select))
}

/// PIDL (`ITEMIDLIST`) からフォルダのパスを取得します（背景右クリック時用）。
fn extract_path_from_pidl(pidl: *const ITEMIDLIST) -> Option<PathBuf> {
    let mut buf = vec![0u16; 32768];
    let ok = unsafe { SHGetPathFromIDListEx(pidl, &mut buf, GPFIDL_DEFAULT) };
    if !ok.as_bool() {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if end == 0 {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&buf[..end])))
}

/// DLL と同一ディレクトリに配置されている `crustgit.exe` の絶対パスを解決します。
fn resolve_crustgit_exe_path() -> Option<PathBuf> {
    let raw_handle = MODULE_HANDLE.load(Ordering::Relaxed);
    if raw_handle == 0 {
        return None;
    }
    let hmodule = HMODULE(raw_handle as *mut core::ffi::c_void);
    // NT カーネルの最大パス長（32,767 文字）を上回るバッファを確保しているため、パス切り詰めは発生しない前提。
    let mut buf = vec![0u16; 32768];
    let len = unsafe { GetModuleFileNameW(hmodule, &mut buf) };
    if len == 0 {
        return None;
    }
    let dll_path = PathBuf::from(OsString::from_wide(&buf[..len as usize]));
    let dir = dll_path.parent()?;
    Some(dir.join("crustgit.exe"))
}

/// `common/assets/crustgit.ico` から `HICON` を生成し、32bpp ARGB `HBITMAP` へ変換して返します。
fn create_crustgit_menu_bitmap() -> windows::Win32::Graphics::Gdi::HBITMAP {
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, HBITMAP, SelectObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIconFromResourceEx, DI_NORMAL, DestroyIcon, DrawIconEx, GetSystemMetrics,
        LR_DEFAULTCOLOR, SM_CXSMICON, SM_CYSMICON,
    };

    const ICO_BYTES: &[u8] = include_bytes!("../../common/assets/crustgit.ico");
    if ICO_BYTES.len() < 6 {
        return HBITMAP::default();
    }
    let count = u16::from_le_bytes([ICO_BYTES[4], ICO_BYTES[5]]) as usize;
    if count == 0 || ICO_BYTES.len() < 6 + count * 16 {
        return HBITMAP::default();
    }

    unsafe {
        let cx = GetSystemMetrics(SM_CXSMICON).max(16);
        let cy = GetSystemMetrics(SM_CYSMICON).max(16);

        // 目標サイズ (cx) に最も近いアイコンエントリを選択
        let mut best_slice: Option<&[u8]> = None;
        let mut best_diff = i32::MAX;
        for idx in 0..count {
            let base = 6 + idx * 16;
            let w_raw = ICO_BYTES[base];
            let w = if w_raw == 0 { 256 } else { w_raw as i32 };
            let size = u32::from_le_bytes([
                ICO_BYTES[base + 8],
                ICO_BYTES[base + 9],
                ICO_BYTES[base + 10],
                ICO_BYTES[base + 11],
            ]) as usize;
            let offset = u32::from_le_bytes([
                ICO_BYTES[base + 12],
                ICO_BYTES[base + 13],
                ICO_BYTES[base + 14],
                ICO_BYTES[base + 15],
            ]) as usize;
            if offset
                .checked_add(size)
                .is_some_and(|end| end <= ICO_BYTES.len())
            {
                let diff = (w - cx).abs();
                if diff < best_diff {
                    best_diff = diff;
                    best_slice = Some(&ICO_BYTES[offset..offset + size]);
                }
            }
        }

        let Some(icon_res) = best_slice else {
            return HBITMAP::default();
        };
        let Ok(hicon) =
            CreateIconFromResourceEx(icon_res, true, 0x0003_0000, cx, cy, LR_DEFAULTCOLOR)
        else {
            return HBITMAP::default();
        };

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: cx,
                biHeight: -cy,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            let _ = DestroyIcon(hicon);
            return HBITMAP::default();
        }
        let Ok(hbmp) = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
            let _ = DeleteDC(hdc);
            let _ = DestroyIcon(hicon);
            return HBITMAP::default();
        };
        if bits.is_null() {
            let _ = DeleteObject(hbmp);
            let _ = DeleteDC(hdc);
            let _ = DestroyIcon(hicon);
            return HBITMAP::default();
        }

        let old_obj = SelectObject(hdc, hbmp);
        let _ = DrawIconEx(hdc, 0, 0, hicon, cx, cy, 0, None, DI_NORMAL);
        SelectObject(hdc, old_obj);
        let _ = DeleteDC(hdc);
        let _ = DestroyIcon(hicon);
        hbmp
    }
}
