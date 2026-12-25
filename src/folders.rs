//! The folder he wants Brain to work in: the list in the window, and the Windows dialog.
use std::fs::{FileType, Metadata};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
use windows::core::Result;

/// The project folders, most recently changed first.
pub fn list() -> Vec<PathBuf> {
    inside(&brain::config().projects, &brain::home())
}

fn inside(roots: &[PathBuf], home: &Path) -> Vec<PathBuf> {
    let home = home.canonicalize().ok();
    let shown = |m: &Metadata| FileType::is_dir(&m.file_type()) && m.file_attributes() & FILE_ATTRIBUTE_HIDDEN.0 == 0;
    let mut found: Vec<(SystemTime, PathBuf)> = roots
        .iter()
        .flat_map(|root| std::fs::read_dir(root).into_iter().flatten().flatten())
        .filter(|f| !f.file_name().to_string_lossy().starts_with('.') && f.metadata().is_ok_and(|m| shown(&m)))
        .map(|f| f.path())
        .filter(|p| p.canonicalize().ok() != home)
        .map(|p| (changed(&p), p))
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found.into_iter().map(|(_, p)| p).collect()
}

/// shortcut: a folder's own time misses edits deeper inside it, so the last commit counts too.
/// Walk the files if the order feels wrong.
fn changed(folder: &Path) -> SystemTime {
    let time = |p: &Path| p.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
    time(folder).max(time(&folder.join(".git/logs/HEAD")))
}

pub fn name(folder: &Path) -> String {
    folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned()
}

/// The Windows dialog, in front of the window. Waits for him, so never call it on the window's thread.
pub fn browse(window: isize) -> Result<Option<PathBuf>> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dialog = dialog()?;
        match dialog.Show(Some(HWND(window as _))) {
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            shown => shown?,
        }
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let folder = path.to_string();
        CoTaskMemFree(Some(path.0 as _));
        Ok(Some(folder?.into()))
    }
}

unsafe fn dialog() -> Result<IFileOpenDialog> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        Ok(dialog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn projects_are_listed_newest_first() {
        let root = std::env::temp_dir().join(format!("brain-folders-{}", std::process::id()));
        let (one, two) = (root.join("one"), root.join("two"));
        for folder in ["one/old", "one/home", "one/.brain", "two/new", "two/committed/.git/logs"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        std::fs::write(one.join("a file.md"), "").unwrap();
        std::fs::write(two.join("committed/.git/logs/HEAD"), "").unwrap();
        let age = |path: PathBuf, hours: u64| {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_FLAG_BACKUP_SEMANTICS: needed to open a folder
            let file = std::fs::OpenOptions::new().write(true).custom_flags(0x0200_0000).open(path).unwrap();
            file.set_modified(SystemTime::now() - Duration::from_secs(hours * 3600)).unwrap();
        };
        age(one.join("old"), 9);
        age(two.join("new"), 5);
        age(two.join("committed"), 20);
        age(two.join("committed/.git/logs/HEAD"), 1);
        let found: Vec<String> = inside(&[one.clone(), two, root.join("missing")], &one.join("home")).iter().map(|p| name(p)).collect();
        assert_eq!(found, ["committed", "new", "old"]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_dialog_picks_folders() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            assert!(dialog().unwrap().GetOptions().unwrap().contains(FOS_PICKFOLDERS)); // built, never shown
        }
    }
}
