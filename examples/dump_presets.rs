//! Prints the factory presets as JSON (used to keep the web prototype in sync).
//! cargo run --release --example dump_presets > presets.json
fn main() {
    let p = dvd_step::pattern::presets();
    println!("{}", serde_json::to_string(&p).unwrap());
}
