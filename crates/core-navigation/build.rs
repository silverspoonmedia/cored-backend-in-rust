// The crate's source tree is watched so route, middleware, and controller edits rebuild: a
// domain file the app scans can never answer from a stale build.
fn main() {
    for changed in ["database/migrations", "src"] {
        println!("cargo::rerun-if-changed={changed}");
    }
}
