use super::*;

pub(super) fn cmd_ohelp(query: &OHelpQuery, state: &GameState) -> String {
    match query {
        OHelpQuery::Overview => ohelp_overview(),
        OHelpQuery::List     => ohelp_list(state),
        OHelpQuery::Search(text) => ohelp_search(text, state),
        OHelpQuery::Desc(text)   => ohelp_desc(text, state),
    }
}

fn ohelp_overview() -> String {
    "\
{Y}Object Reference  (ohelp){/}

  ohelp -list             list all registered objects
  ohelp <name>            search by name (partial match)
  ohelp -desc <text>      search descriptions
  ohelp <object_id>       full detail for a specific object\n"
        .to_string()
}

fn ohelp_list(state: &GameState) -> String {
    let reg = &state.world.object_registry;
    if reg.is_empty() {
        return "No objects are registered.\n".to_string();
    }
    let mut templates: Vec<&ObjectTemplate> = reg.values().collect();
    templates.sort_by_key(|t| t.id.as_str());

    let mut out = format!("{{Y}}Object Registry{{/}} — {} object{}\n\n", templates.len(),
        if templates.len() == 1 { "" } else { "s" });
    for t in &templates {
        out.push_str(&format!(
            "  {{c}}{:<26}{{/}} {:<38}  {}/{}\n",
            t.id, t.short,
            obj_category_label(&t.category),
            obj_material_label(&t.material),
        ));
    }
    out
}

fn ohelp_search(text: &str, state: &GameState) -> String {
    let reg = &state.world.object_registry;

    // Exact id match → full detail.
    if let Some(t) = reg.get(text) {
        return ohelp_detail(t);
    }

    // Substring match on any name.
    let mut matches: Vec<&ObjectTemplate> = reg.values()
        .filter(|t| t.names.iter().any(|n| n.contains(text)))
        .collect();

    if matches.is_empty() {
        return format!("No objects match '{}'.\n", text);
    }
    matches.sort_by_key(|t| t.id.as_str());

    let mut out = format!("{{Y}}Objects matching '{}'{{/}} — {} found\n\n", text, matches.len());
    for t in &matches {
        out.push_str(&format!(
            "  {{c}}{:<26}{{/}} {:<38}  {}/{}\n",
            t.id, t.short,
            obj_category_label(&t.category),
            obj_material_label(&t.material),
        ));
    }
    out
}

fn ohelp_desc(text: &str, state: &GameState) -> String {
    let reg = &state.world.object_registry;
    let needle = text.to_lowercase();
    let mut matches: Vec<&ObjectTemplate> = reg.values()
        .filter(|t| t.description.to_lowercase().contains(&needle))
        .collect();

    if matches.is_empty() {
        return format!("No object descriptions contain '{}'.\n", text);
    }
    matches.sort_by_key(|t| t.id.as_str());

    let mut out = format!(
        "{{Y}}Objects with description matching '{}'{{/}} — {} found\n\n",
        text, matches.len()
    );
    for t in &matches {
        out.push_str(&format!(
            "  {{c}}{:<26}{{/}} {}\n",
            t.id, t.short,
        ));
    }
    out
}

fn ohelp_detail(t: &ObjectTemplate) -> String {
    let flags: Vec<&str> = t.flags.iter().map(obj_flag_label).collect();
    let flags_str = if flags.is_empty() { "none".to_string() } else { flags.join(", ") };
    let names_str = t.names.join(", ");

    let holds = if t.is_container() {
        format!("  Holds:     {} volume points, nothing bigger than {}\n", t.capacity, obj_volume_label(&t.volume))
    } else {
        String::new()
    };
    format!(
        "{{Y}}{id}{{/}}  [{{c}}{cat}{{/}}]\n\n  Names:     {names}\n  Short:     {short}\n  Weight:    {wt:<10}  Volume: {volume:<10}  Material: {mat}\n{holds}  Value:     {val}\n  Flags:     {flags}\n\n  {desc}\n",
        id   = t.id,
        cat  = obj_category_label(&t.category),
        names = names_str,
        short = t.short,
        wt   = obj_weight_label(&t.weight),
        volume = obj_volume_label(&t.volume),
        mat  = obj_material_label(&t.material),
        val  = t.value,
        flags = flags_str,
        desc = t.description,
    )
}

pub(super) fn obj_category_label(c: &ObjectCategory) -> &'static str {
    match c {
        ObjectCategory::Weapon       => "weapon",
        ObjectCategory::Armor        => "armor",
        ObjectCategory::Tool         => "tool",
        ObjectCategory::Consumable   => "consumable",
        ObjectCategory::Component    => "component",
        ObjectCategory::Container    => "container",
        ObjectCategory::Data         => "data",
        ObjectCategory::Currency     => "currency",
        ObjectCategory::TradeGood    => "trade_good",
        ObjectCategory::Quest        => "quest",
        ObjectCategory::Bonded       => "bonded",
        ObjectCategory::Structural      => "structural",
        ObjectCategory::CraftingStation => "crafting_station",
        ObjectCategory::Environmental   => "environmental",
        ObjectCategory::Toggle          => "toggle",
        ObjectCategory::Commerce        => "commerce",
        ObjectCategory::Coherence       => "coherence",
    }
}

fn obj_weight_label(w: &Weight) -> &'static str {
    match w {
        Weight::Tiny   => "tiny",
        Weight::Light  => "light",
        Weight::Medium => "medium",
        Weight::Heavy  => "heavy",
    }
}

fn obj_volume_label(b: &Volume) -> &'static str {
    match b {
        Volume::Tiny   => "tiny",
        Volume::Small  => "small",
        Volume::Medium => "medium",
        Volume::Large  => "large",
        Volume::Huge   => "huge",
    }
}

pub(super) fn obj_material_label(m: &Material) -> &'static str {
    match m {
        Material::Metal        => "metal",
        Material::Composite    => "composite",
        Material::Fabric       => "fabric",
        Material::Organic      => "organic",
        Material::AlienOrganic => "alien_organic",
        Material::Electronic   => "electronic",
        Material::Paper        => "paper",
        Material::Ceramic      => "ceramic",
        Material::Crystal      => "crystal",
        Material::Unknown      => "unknown",
    }
}

pub(super) fn obj_flag_label(f: &ObjectFlag) -> &'static str {
    match f {
        ObjectFlag::NoDrop        => "NO_DROP",
        ObjectFlag::NoSell        => "NO_SELL",
        ObjectFlag::NoGive        => "NO_GIVE",
        ObjectFlag::NoTrade       => "NO_TRADE",
        ObjectFlag::Bonded        => "BONDED",
        ObjectFlag::EarthOrigin   => "EARTH_ORIGIN",
        ObjectFlag::CorporateIssue => "CORPORATE_ISSUE",
        ObjectFlag::SettlerMade   => "SETTLER_MADE",
        ObjectFlag::AlienMade     => "ALIEN_MADE",
        ObjectFlag::Salvaged      => "SALVAGED",
        ObjectFlag::Stackable     => "STACKABLE",
        ObjectFlag::TwoHanded     => "TWO_HANDED",
        ObjectFlag::LightSource   => "LIGHT_SOURCE",
        ObjectFlag::Perishable    => "PERISHABLE",
        ObjectFlag::Restricted    => "RESTRICTED",
        ObjectFlag::Hidden        => "HIDDEN",
        ObjectFlag::Quest         => "QUEST",
        ObjectFlag::Personal      => "PERSONAL",
        ObjectFlag::Closeable     => "CLOSEABLE",
        ObjectFlag::ClearingTool  => "CLEARING_TOOL",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::test_support::*;

    #[test]
    fn a_container_shows_its_room() {
        let state = make_state_with_container();
        let out = ohelp_search("bag", &state);
        assert!(out.contains("  Holds:     50 volume points, nothing bigger than small\n"), "{out}");
        assert!(!ohelp_search("pebble", &state).contains("Holds:"));
    }
}
