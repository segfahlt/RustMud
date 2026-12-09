use schemars::schema_for;
use rustmud::help::HelpTopics;
use rustmud::world::loader::ZoneFile;

/// `schema` or `schema zone` prints the zone file schema; `schema help` the
/// one for `data/world/help.json`.
fn main() {
    let schema = match std::env::args().nth(1).as_deref() {
        None | Some("zone") => schema_for!(ZoneFile),
        Some("help")        => schema_for!(HelpTopics),
        Some(other)         => {
            eprintln!("Unknown schema '{other}'. Use 'zone' or 'help'.");
            std::process::exit(2);
        }
    };
    println!("{}", serde_json::to_string_pretty(&schema).unwrap());
}
