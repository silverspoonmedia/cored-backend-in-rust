// Editing a migration rebuilds the crate. Adding or removing one doesn't, because Cargo can't
// watch a directory for a macro. The source tree is watched by hand: a route or handler that
// changed without a rebuild is a stale artifact answering the harness.
fn main() {
    for changed in ["database/migrations", "database/schema", "src"] {
        println!("cargo::rerun-if-changed={changed}");
    }
}
