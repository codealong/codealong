//! File and folder picker on Windows: the shell's `IFileOpenDialog`, asked for directly because the
//! crates that wrap it (rfd 0.18) have no way to name its button. It runs on a thread of its own so the
//! main thread stays responsive while the modal dialog is up.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use tauri::Window;
use windows::core::{Error, Result as Com, HRESULT, HSTRING};
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};
use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH};

/// Shows a picker attached to `window`, calling `done` once closed.
pub(super) fn open(window: Window, start: Option<PathBuf>, picks: super::Picks, done: impl FnOnce(Result<Vec<PathBuf>, String>) + Send + 'static) -> Result<(), String> {
    // A window's handle is a number that's good on any thread, though its type says it isn't.
    let owner = window.hwnd().map_or(0, |h| h.0 as isize);
    std::thread::spawn(move || done(show(owner, start, &picks)));
    Ok(())
}

/// Starts COM on this thread for as long as the dialog is up.
fn show(owner: isize, start: Option<PathBuf>, picks: &super::Picks) -> Result<Vec<PathBuf>, String> {
    // An error can hold an object of COM's too, so it's put in words while COM is there.
    let said = |e: Error| format!("Windows couldn't open its file picker: {}", e.message());
    // SAFETY: a start that worked is ended once, with nothing of what `ask` got left.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok().map_err(said)?;
        let picked = match ask(owner, start, picks) {
            Err(e) if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => Ok(Vec::new()),
            picked => picked.map_err(said),
        };
        CoUninitialize();
        picked
    }
}

/// The dialog, and what was picked in it.
///
/// # Safety
/// COM has to be started on this thread.
unsafe fn ask(owner: isize, start: Option<PathBuf>, picks: &super::Picks) -> Com<Vec<PathBuf>> {
    // SAFETY: `owner` is a window of the app's, or 0 for none; one that closed meanwhile is an error
    // Windows gives back. The strings outlive the calls they're handed to, which copy them, and a
    // picked item's path is ours to free.
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        // Only what has a path: a library or a phone can be picked in it otherwise.
        let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM;
        if picks.many {
            options |= FOS_ALLOWMULTISELECT;
        }
        if !picks.files {
            options |= FOS_PICKFOLDERS;
        }
        dialog.SetOptions(options)?;
        dialog.SetTitle(&HSTRING::from(picks.title))?;
        dialog.SetOkButtonLabel(&HSTRING::from(picks.button))?;
        // A folder that has gone is no reason not to ask: it opens where you last were.
        let start = start.and_then(|dir| SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dunce::simplified(&dir).as_os_str()), None).ok());
        if let Some(folder) = start {
            dialog.SetFolder(&folder)?;
        }
        dialog.Show(Some(HWND(owner as *mut _)))?;
        let picked = dialog.GetResults()?;
        (0..picked.GetCount()?)
            .map(|n| {
                let name = picked.GetItemAt(n)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let path = PathBuf::from(OsString::from_wide(name.as_wide()));
                CoTaskMemFree(Some(name.0 as *const _));
                Ok(path)
            })
            .collect()
    }
}
