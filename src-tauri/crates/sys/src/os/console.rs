//! The console Codealong runs in on Windows. The app, its server and the `codealong` command are one
//! program there, a console one: a shell waits for the command, and it prints, reads its input and
//! leaves its exit code there. Windows opens a terminal window for a console program nobody
//! started in a terminal, which the app is, and it stayed open beside the app. Marked as a windowed
//! program it has none, but no shell waits for it.
//!
//! So its manifest (src-tauri/app.manifest) has Windows, from 11 24H2, give it no console but the one
//! it's started in, and it takes its own here, as it starts (`take`). It has to have one: a console
//! program (git, gh, a harness's) started by one without a console gets a window of its own, and one
//! started by another inherits its starter's, seen or not.
//!
//! macOS and Linux have no such thing: a program is given its input and output and nothing else.

/// Whose console it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Console {
    /// The one its starter asked for, as any console program has: the shell's it was typed in, one
    /// without a window for an agent or a hook that hides what it runs, none for one that wants none.
    AsStarted,
    /// One nobody sees, unless it was started in a terminal.
    Unseen,
}

/// Takes the console this process runs in. Before it prints, starts a program or a thread. Nothing
/// to do on macOS and Linux.
#[cfg(unix)]
pub fn take(_console: Console) {}

/// Windows before 11 24H2 has opened the window by now, and it's hidden: it shows for a moment, and
/// stays in the taskbar, minimized, where Windows Terminal is what opens consoles (it takes hiding
/// its window for minimizing it).
#[cfg(windows)]
pub fn take(console: Console) {
    use windows_sys::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_UNKNOWN};
    use windows_sys::Win32::System::Console::{GetConsoleProcessList, GetConsoleWindow, GetStdHandle, SetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
    use windows_sys::Win32::System::Threading::{GetStartupInfoW, STARTF_USESTDHANDLES, STARTUPINFOW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
    // A new console becomes its input and output, in place of the pipes or files it was given: those
    // are put back, and nothing too where its starter gave it that, or it'd wait for a keyboard
    // nobody has. Not what was never given for one: from the taskbar, its output is a monitor's handle.
    // SAFETY: Windows fills in the startup info, and the rest asks for this process's own handles,
    // and what kind each is, whatever it is.
    let given = unsafe {
        let mut startup: STARTUPINFOW = std::mem::zeroed();
        GetStartupInfoW(&mut startup);
        [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|which| {
            let handle = GetStdHandle(which);
            (which, handle, startup.dwFlags & STARTF_USESTDHANDLES != 0 || GetFileType(handle) != FILE_TYPE_UNKNOWN)
        })
    };
    if allocate(console) {
        for (which, handle, _) in given.into_iter().filter(|(_, _, for_it)| *for_it) {
            // SAFETY: a handle this process was given, which nothing has closed.
            unsafe { SetStdHandle(which, handle) };
        }
    } else if console == Console::Unseen {
        // Alone in its console, it's the one Windows opened it for; a shell would be there too.
        let mut pids = [0u32; 2];
        // SAFETY: the list is as long as it's said to be, and hiding no window does nothing.
        unsafe {
            if GetConsoleProcessList(pids.as_mut_ptr(), pids.len() as u32) == 1 {
                ShowWindow(GetConsoleWindow(), SW_HIDE);
            }
        }
    }
}

/// `AllocConsoleWithOptions`: the console this process is in already, or a new one. False where
/// Windows hasn't the call, before 11 24H2 as the manifest's policy: it's looked for as this runs, as
/// Windows wouldn't start a program that names it, and windows-sys doesn't.
#[cfg(windows)]
fn allocate(console: Console) -> bool {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    /// `ALLOC_CONSOLE_OPTIONS`.
    #[repr(C)]
    struct Options {
        mode: i32,
        use_show_window: i32,
        show_window: u16,
    }
    type Allocate = unsafe extern "system" fn(*const Options, *mut i32) -> i32;
    let mode = match console {
        Console::AsStarted => 0, // ALLOC_CONSOLE_MODE_DEFAULT
        Console::Unseen => 2,    // ALLOC_CONSOLE_MODE_NO_WINDOW
    };
    // SAFETY: kernel32 is in every process for as long as it runs, and the call is declared as
    // Microsoft documents it (consoleapi.h).
    unsafe {
        let Some(found) = GetProcAddress(GetModuleHandleW(windows_sys::w!("kernel32.dll")), windows_sys::s!("AllocConsoleWithOptions")) else { return false };
        let allocate: Allocate = std::mem::transmute(found);
        let mut which = 0;
        allocate(&Options { mode, use_show_window: 0, show_window: 0 }, &mut which) >= 0
    }
}
