// Recompile build-script-build itself whenever another checkout builds into shared target dir.
const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

/// What Windows reads in the binary before it runs it. Tauri writes it into every binary of this crate,
/// the tests' too, in place of its own, a line at a time and each after a space: so it opens with
/// `<assembly`, as Windows takes an `<?xml …?>` only as the very first thing. It asks for two things:
///
/// - Common Controls 6, as Tauri's own does: the comctl32.dll that has TaskDialogIndirect, which the
///   binary imports (Tauri's dialogs). Windows won't start a binary without it
///   (STATUS_ENTRYPOINT_NOT_FOUND).
/// - No console but one it's started in (`consoleAllocationPolicy`), so no terminal window opens with
///   the app. It makes its own as it starts: os/console.rs, which has the whole of it.
const APP_MANIFEST: &str = include_str!("app.manifest");

fn main() {
    // Re-run whenever another checkout builds into the shared CARGO_TARGET_DIR.
    println!("cargo:rerun-if-env-changed=CODEALONG_CHECKOUT");
    let mut attributes = tauri_build::Attributes::new();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        attributes = attributes.windows_attributes(tauri_build::WindowsAttributes::new().app_manifest(APP_MANIFEST));
    }
    // As tauri_build::build() does with its error, which takes the default attributes.
    if let Err(error) = tauri_build::try_build(attributes) {
        println!("{error:#}");
        std::process::exit(1);
    }
}
