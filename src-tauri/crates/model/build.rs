// Recompile build-script-build itself whenever another checkout builds into shared target dir.
const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

fn main() {
    println!("cargo:rerun-if-env-changed=CODEALONG_CHECKOUT");
}
