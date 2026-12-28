//! Direct2D + DirectWrite を用いた Codicons アイコン `HBITMAP` 生成モジュール。
//!
//! Windows エクスプローラーのコンテキストメニュー項目（`MENUITEMINFOW.hbmpItem`）向けに、
//! メモリ上に埋め込んだ `codicon.ttf` を `IDWriteFactory5` + `IDWriteInMemoryFontFileLoader` で
//! 読み込み、単色で描画した 32bit ARGB（BGRA プレマルチプライド）
//! トップダウン DIBSection を生成します。

use std::ffi::c_void;
use std::mem::{size_of, ManuallyDrop};

use crustgit_common::CODICON_FONT_BYTES;
use windows::core::{w, Interface};
use windows::Win32::Foundation::{BOOL, RECT};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1RenderTarget,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_USAGE_NONE,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory5, IDWriteFontFace, IDWriteFontFile,
    IDWriteInMemoryFontFileLoader, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FACE_TYPE_TRUETYPE,
    DWRITE_FONT_METRICS, DWRITE_FONT_SIMULATIONS_NONE, DWRITE_GLYPH_METRICS, DWRITE_GLYPH_RUN,
    DWRITE_MEASURING_MODE_NATURAL,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON, SM_CYSMICON};

/// `IDWriteInMemoryFontFileLoader` の登録解除を `Drop` 時に保証するガード。
struct FontLoaderGuard {
    factory: IDWriteFactory5,
    loader: IDWriteInMemoryFontFileLoader,
}

impl Drop for FontLoaderGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = self.factory.UnregisterFontFileLoader(&self.loader);
        }
    }
}

/// Direct2D / DirectWrite リソースをキャッシュし、複数アイコンを効率的に描画するレンダラー。
pub struct IconRenderer {
    font_face: IDWriteFontFace,
    font_metrics: DWRITE_FONT_METRICS,
    render_target: ID2D1DCRenderTarget,
    _d2d_factory: ID2D1Factory,
    // font_face を先に解放してからローダー登録を解除するため、末尾側に配置する
    _loader_guard: FontLoaderGuard,
    default_rgb: (f32, f32, f32),
}

impl IconRenderer {
    /// Direct2D / DirectWrite ファクトリ、メモリ上の `codicon.ttf` フォントフェイス、
    /// DC レンダーターゲット、およびデフォルトテーマ RGB 色を初期化・キャッシュします。
    pub fn new() -> windows::core::Result<Self> {
        let d2d_factory: ID2D1Factory =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let dwrite_factory: IDWriteFactory5 =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };

        let loader: IDWriteInMemoryFontFileLoader =
            unsafe { dwrite_factory.CreateInMemoryFontFileLoader()? };
        unsafe {
            dwrite_factory.RegisterFontFileLoader(&loader)?;
        }
        let loader_guard = FontLoaderGuard {
            factory: dwrite_factory.clone(),
            loader: loader.clone(),
        };

        let font_file: IDWriteFontFile = unsafe {
            loader.CreateInMemoryFontFileReference(
                &dwrite_factory,
                CODICON_FONT_BYTES.as_ptr() as *const c_void,
                CODICON_FONT_BYTES.len() as u32,
                None,
            )?
        };

        let font_files = [Some(font_file)];
        let font_face: IDWriteFontFace = unsafe {
            dwrite_factory.CreateFontFace(
                DWRITE_FONT_FACE_TYPE_TRUETYPE,
                &font_files,
                0,
                DWRITE_FONT_SIMULATIONS_NONE,
            )?
        };

        let mut font_metrics = DWRITE_FONT_METRICS::default();
        unsafe {
            font_face.GetMetrics(&mut font_metrics);
        }

        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let render_target: ID2D1DCRenderTarget =
            unsafe { d2d_factory.CreateDCRenderTarget(&props)? };

        let default_rgb = default_icon_rgb();

        Ok(Self {
            font_face,
            font_metrics,
            render_target,
            _d2d_factory: d2d_factory,
            _loader_guard: loader_guard,
            default_rgb,
        })
    }

    /// 指定された Codicons アイコン文字を描画した 32bit ARGB `HBITMAP` を生成します。
    ///
    /// 描画に失敗した場合はパニックせず `HBITMAP::default()` を返します。
    pub fn render_icon(&self, icon: char, custom_rgb: Option<(f32, f32, f32)>) -> HBITMAP {
        self.try_render_icon(icon, custom_rgb).unwrap_or_default()
    }

    /// アイコン描画の実処理。失敗時は途中まで確保した GDI リソースを解放して `Err` を返します。
    fn try_render_icon(
        &self,
        icon: char,
        custom_rgb: Option<(f32, f32, f32)>,
    ) -> windows::core::Result<HBITMAP> {
        let raw_w = unsafe { GetSystemMetrics(SM_CXSMICON) };
        let raw_h = unsafe { GetSystemMetrics(SM_CYSMICON) };
        let width = if raw_w > 0 { raw_w } else { 16 };
        let height = if raw_h > 0 { raw_h } else { 16 };

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut c_void = core::ptr::null_mut();
        let hbmp = unsafe { CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)? };

        if bits.is_null() {
            unsafe {
                let _ = DeleteObject(hbmp);
            }
            return Ok(HBITMAP::default());
        }

        unsafe {
            core::ptr::write_bytes(bits, 0, (width as usize) * (height as usize) * 4);
        }

        let hdc = unsafe { CreateCompatibleDC(None) };
        if hdc.is_invalid() {
            unsafe {
                let _ = DeleteObject(hbmp);
            }
            return Ok(HBITMAP::default());
        }

        let old_bmp = unsafe { SelectObject(hdc, hbmp) };
        let draw_result = self.render_icon_to_dc(hdc, width, height, icon, custom_rgb);

        unsafe {
            SelectObject(hdc, old_bmp);
            let _ = DeleteDC(hdc);
        }

        if let Err(e) = draw_result {
            unsafe {
                let _ = DeleteObject(hbmp);
            }
            return Err(e);
        }

        Ok(hbmp)
    }
}

/// 指定された Codicons アイコン文字を描画した 32bit ARGB `HBITMAP` を生成します。
///
/// 描画に失敗した場合はパニックせず `HBITMAP::default()` を返します。
pub fn create_icon_menu_bitmap(icon: char) -> HBITMAP {
    IconRenderer::new()
        .map(|r| r.render_icon(icon, None))
        .unwrap_or_default()
}

/// 指定された Codicons アイコン文字と RGB 色で描画した 32bit ARGB `HBITMAP` を生成します。
///
/// 描画に失敗した場合はパニックせず `HBITMAP::default()` を返します。
pub fn create_colored_icon_menu_bitmap(icon: char, rgb: (f32, f32, f32)) -> HBITMAP {
    IconRenderer::new()
        .map(|r| r.render_icon(icon, Some(rgb)))
        .unwrap_or_default()
}

/// Windows のテーマ設定（`AppsUseLightTheme`）に応じてデフォルトのアイコン RGB 色を返します。
fn default_icon_rgb() -> (f32, f32, f32) {
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
    };
    let mut value: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut c_void),
            Some(&mut size),
        )
    };
    if status.is_ok() && value == 0 {
        (0.92, 0.92, 0.94)
    } else {
        (0.12, 0.12, 0.14)
    }
}

impl IconRenderer {
    /// キャッシュ済みの Direct2D / DirectWrite リソースを用いてメモリ DC へアイコンを描画します。
    fn render_icon_to_dc(
        &self,
        hdc: windows::Win32::Graphics::Gdi::HDC,
        width: i32,
        height: i32,
        icon: char,
        custom_rgb: Option<(f32, f32, f32)>,
    ) -> windows::core::Result<()> {
        let rect = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        unsafe {
            self.render_target.BindDC(hdc, &rect)?;
        }

        // グリフの実バウンディングボックスを取得し、最小余白で最大サイズかつ中央配置となるスケールを算出
        let units_per_em = (self.font_metrics.designUnitsPerEm as f32).max(1.0);

        let codepoint = icon as u32;
        let mut glyph_index: u16 = 0;
        unsafe {
            self.font_face
                .GetGlyphIndices(&codepoint, 1, &mut glyph_index)?;
        }

        let mut gm = DWRITE_GLYPH_METRICS::default();
        unsafe {
            self.font_face
                .GetDesignGlyphMetrics(&glyph_index, 1, &mut gm, false)?;
        }

        let ink_left = gm.leftSideBearing as f32;
        let ink_right = (gm.advanceWidth as i32 - gm.rightSideBearing) as f32;
        let ink_top = (gm.topSideBearing - gm.verticalOriginY) as f32;
        let ink_bottom =
            ink_top + (gm.advanceHeight as i32 - gm.topSideBearing - gm.bottomSideBearing) as f32;

        let ink_w = ink_right - ink_left;
        let ink_h = ink_bottom - ink_top;

        // アンチエイリアス外周（約 0.5px）がビットマップ端で切れない最小限の安全余白を確保
        let margin = (width.min(height) as f32 * 0.03).max(0.5);
        let avail_w = (width as f32 - margin * 2.0).max(1.0);
        let avail_h = (height as f32 - margin * 2.0).max(1.0);

        let (font_em_size, origin_x, origin_y) = if ink_w > 0.0 && ink_h > 0.0 {
            let scale = (avail_w / ink_w).min(avail_h / ink_h);
            let ink_cx = (ink_left + ink_right) * 0.5;
            let ink_cy = (ink_top + ink_bottom) * 0.5;
            (
                scale * units_per_em,
                width as f32 * 0.5 - ink_cx * scale,
                height as f32 * 0.5 - ink_cy * scale,
            )
        } else {
            (avail_h, width as f32 * 0.5, height as f32 * 0.5)
        };

        // ID2D1RenderTarget へキャストし、透過背景向けグレースケール AA ＋単色ブラシでグリフを描画
        let rt: ID2D1RenderTarget = self.render_target.cast()?;
        let (r, g, b) = custom_rgb.unwrap_or(self.default_rgb);
        let brush = unsafe {
            rt.CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a: 1.0 }, None)?
        };

        let glyph_advance = 0.0f32;
        let glyph_run = DWRITE_GLYPH_RUN {
            fontFace: ManuallyDrop::new(Some(self.font_face.clone())),
            fontEmSize: font_em_size,
            glyphCount: 1,
            glyphIndices: &glyph_index,
            glyphAdvances: &glyph_advance,
            glyphOffsets: core::ptr::null(),
            isSideways: BOOL(0),
            bidiLevel: 0,
        };
        let baseline_origin = D2D_POINT_2F {
            x: origin_x,
            y: origin_y,
        };

        unsafe {
            rt.BeginDraw();
            // 透過背景（PREMULTIPLIED）上で ClearType 色滲みを防ぐためグレースケール AA を明示
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            // 背景を完全透明でクリア
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
            rt.DrawGlyphRun(
                baseline_origin,
                &glyph_run,
                &brush,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            let draw_res = rt.EndDraw(None, None);
            ManuallyDrop::into_inner(glyph_run.fontFace);
            draw_res?;
        }

        Ok(())
    }
}
