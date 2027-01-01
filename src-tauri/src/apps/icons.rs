use super::{windows::local_path, InstalledApp};
use ::windows::{
    core::HSTRING,
    Win32::{
        Foundation::SIZE,
        Graphics::Gdi::*,
        System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED},
        UI::Shell::{
            IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY, SIIGBF_SCALEUP,
        },
    },
};
use std::path::Path;

fn source(app: &InstalledApp) -> Option<String> {
    if app.source == "store" {
        let (family, id) = app.icon.split_once('!')?;
        return (app.id.strip_prefix("package:") == Some(family)
            && super::windows::package_identifier(id))
        .then(|| format!(r"shell:AppsFolder\{}", app.icon));
    }
    let raw = app
        .icon
        .rsplit_once(',')
        .filter(|(_, n)| n.trim().parse::<i32>().is_ok())
        .map_or(app.icon.as_str(), |(p, _)| p);
    let path = Path::new(raw.trim().trim_matches('"'));
    if local_path(path)
        && path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("exe") || s.eq_ignore_ascii_case("ico"))
        && path.is_file()
    {
        return Some(path.to_string_lossy().into_owned());
    }
    // Only try the application's own executable, never launch a process.
    let folder = app
        .locations
        .iter()
        .find(|l| l.role == "install" && !l.shared)?;
    let dir = Path::new(&folder.path);
    if !local_path(dir) {
        return None;
    }
    let name = app.name.to_lowercase().replace(' ', "");
    std::fs::read_dir(dir)
        .ok()?
        .take(128)
        .flatten()
        .find_map(|file| {
            let p = file.path();
            let stem = p.file_stem()?.to_str()?.to_lowercase().replace(' ', "");
            (p.extension()?.eq_ignore_ascii_case("exe")
                && stem.len() >= 3
                && name.contains(&stem)
                && file.file_type().ok()?.is_file())
            .then(|| p.to_string_lossy().into_owned())
        })
}

pub fn read(app: &InstalledApp) -> Option<Vec<u8>> {
    let path = HSTRING::from(source(app)?);
    // Each blocking worker owns its COM initialization and bitmap for this call.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let bitmap = (|| {
            let factory: IShellItemImageFactory = SHCreateItemFromParsingName(&path, None).ok()?;
            factory
                .GetImage(SIZE { cx: 32, cy: 32 }, SIIGBF_ICONONLY | SIIGBF_SCALEUP)
                .ok()
        })();
        CoUninitialize();
        let bitmap = bitmap?;
        // Never ask GDI to write a differently sized shell bitmap into our fixed buffer.
        let mut shape = BITMAP::default();
        if GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&mut shape as *mut BITMAP).cast()),
        ) == 0
            || shape.bmWidth != 32
            || shape.bmHeight != 32
        {
            let _ = DeleteObject(bitmap.into());
            return None;
        }
        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: 32,
            biHeight: -32,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let mut pixels = vec![0u8; 32 * 32 * 4];
        let dc = CreateCompatibleDC(None);
        let rows = if dc.is_invalid() {
            0
        } else {
            let rows = GetDIBits(
                dc,
                bitmap,
                0,
                32,
                Some(pixels.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            );
            let _ = DeleteDC(dc);
            rows
        };
        let _ = DeleteObject(bitmap.into());
        if rows != 32 || pixels.chunks_exact(4).all(|p| p[3] == 0) {
            return None;
        }
        for p in pixels.chunks_exact_mut(4) {
            p.swap(0, 2);
            let alpha = p[3] as u16;
            if alpha > 0 && alpha < 255 {
                for channel in &mut p[..3] {
                    *channel = ((*channel as u16 * 255) / alpha).min(255) as u8;
                }
            }
        }
        Some(pixels)
    }
}
