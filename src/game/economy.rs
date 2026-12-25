//! Economy Phase 1: stackable `credit_chip` currency, banking terminals,
//! and static NPC vendor shops (`design/economy.md`).

use super::GameState;
use crate::mob::Player;
use crate::world::object::{best_match, ObjectFlag, ObjectInstance};
use crate::world::{PlayerLocation, Shop};

pub const CREDIT_CHIP_ID: &str = "credit_chip";

/// Total credits carried across all `credit_chip` stacks in inventory.
pub fn carried_credits(p: &Player) -> u64 {
    p.inventory.iter()
        .filter(|o| o.template_id == CREDIT_CHIP_ID)
        .map(|o| u64::from(o.quantity.max(1)))
        .sum()
}

/// Adds `amount` credits to the player's `credit_chip` stack (creating one if needed).
pub fn add_credits(p: &mut Player, amount: u64) {
    if amount == 0 {
        return;
    }
    let mut rem = amount;
    if let Some(chip) = p.inventory.iter_mut().find(|o| o.template_id == CREDIT_CHIP_ID) {
        let space = u64::from(u32::MAX.saturating_sub(chip.quantity));
        let add = rem.min(space);
        chip.quantity += add as u32;
        rem -= add;
    }
    while rem > 0 {
        let chunk = rem.min(u64::from(u32::MAX)) as u32;
        let mut obj = ObjectInstance::new(CREDIT_CHIP_ID);
        obj.quantity = chunk;
        p.inventory.push(obj);
        rem -= u64::from(chunk);
    }
}

/// Deducts `amount` credits from the player's `credit_chip` stacks.
/// Returns `false` (and leaves inventory untouched) if they cannot afford it.
pub fn spend_credits(p: &mut Player, amount: u64) -> bool {
    if carried_credits(p) < amount {
        return false;
    }
    let mut rem = amount;
    let mut i = 0;
    while i < p.inventory.len() && rem > 0 {
        if p.inventory[i].template_id == CREDIT_CHIP_ID {
            let have = u64::from(p.inventory[i].quantity.max(1));
            if have <= rem {
                rem -= have;
                p.inventory.remove(i);
                continue;
            } else {
                p.inventory[i].quantity -= rem as u32;
                rem = 0;
            }
        }
        i += 1;
    }
    true
}

/// Returns the active shop at `loc` and the keeper's name (if run by an NPC).
/// Checks NPC-owned shops here first, then room shops (which require an NPC
/// present unless `shop.automated` is true).
fn shop_here(loc: PlayerLocation, state: &GameState) -> Result<(Shop, Option<String>), &'static str> {
    let npcs_here: Vec<&crate::world::npc_template::NpcTemplate> = state.npcs.iter()
        .filter(|n| n.location == loc)
        .filter_map(|n| state.world.npc_templates.get(&n.id))
        .collect();
    for npc in &npcs_here {
        if let Some(shop) = &npc.shop {
            return Ok((shop.clone(), Some(npc.name.clone())));
        }
    }
    if let PlayerLocation::Room { room_id } = loc
        && let Some(room) = state.world.get_room(room_id)
        && let Some(shop) = &room.shop
    {
        if shop.automated {
            return Ok((shop.clone(), None));
        }
        if let Some(keeper) = npcs_here.first() {
            return Ok((shop.clone(), Some(keeper.name.clone())));
        }
        return Err("There is no one here to run the shop.\n");
    }
    Err("There is no shop here.\n")
}

fn at_bank(loc: PlayerLocation, state: &GameState) -> bool {
    let PlayerLocation::Room { room_id } = loc else { return false };
    state.world.get_room(room_id).is_some_and(|r| r.bank)
}

fn parse_amount(arg: &str, max: u64) -> Result<u64, &'static str> {
    let t = arg.trim();
    if t.eq_ignore_ascii_case("all") {
        return if max == 0 { Err("nothing") } else { Ok(max) };
    }
    let n: u64 = t.parse().map_err(|_| "bad")?;
    if n == 0 { return Err("bad"); }
    Ok(n)
}

pub(super) fn cmd_balance(client_id: u32, state: &GameState) -> String {
    let Some(p) = state.players.get(&client_id) else { return String::new() };
    let carried = carried_credits(p);
    let bank = p.bank_balance;
    let total = carried.saturating_add(bank);
    format!(
        "{{W}}Credits{{/}}\n{{K}}{}{{/}}\n\
         \x20 {{c}}Carried (chip):{{/}} {{Y}}{carried} cr{{/}}\n\
         \x20 {{c}}Bank balance:{{/}}   {{Y}}{bank} cr{{/}}\n\
         \x20 {{c}}Total:{{/}}          {{G}}{total} cr{{/}}\n",
        "─".repeat(36)
    )
}

pub(super) fn cmd_deposit(arg: &str, client_id: u32, state: &mut GameState) -> String {
    let Some((loc, carried)) = state.players.get(&client_id).map(|p| (p.core.location, carried_credits(p))) else {
        return String::new();
    };
    if !at_bank(loc, state) {
        return "You need to be at a banking terminal to deposit credits.\n".to_string();
    }
    let amount = match parse_amount(arg, carried) {
        Ok(n) => n,
        Err("nothing") => return "You aren't carrying any credits to deposit.\n".to_string(),
        Err(_) => return "Usage: deposit <amount | all>\n".to_string(),
    };
    if !state.world.object_registry.contains_key(CREDIT_CHIP_ID) {
        return "The banking terminal is offline (missing credit_chip template).\n".to_string();
    }
    let Some(p) = state.players.get_mut(&client_id) else { return String::new() };
    if !spend_credits(p, amount) {
        return format!("You only have {carried} cr on your chip.\n");
    }
    p.bank_balance = p.bank_balance.saturating_add(amount);
    format!("{{G}}Deposited {amount} cr.{{/}} Bank balance: {{Y}}{} cr{{/}} (carried: {{Y}}{} cr{{/}}).\n",
        p.bank_balance, carried_credits(p))
}

pub(super) fn cmd_withdraw(arg: &str, client_id: u32, state: &mut GameState) -> String {
    let Some((loc, bank)) = state.players.get(&client_id).map(|p| (p.core.location, p.bank_balance)) else {
        return String::new();
    };
    if !at_bank(loc, state) {
        return "You need to be at a banking terminal to withdraw credits.\n".to_string();
    }
    let amount = match parse_amount(arg, bank) {
        Ok(n) => n,
        Err("nothing") => return "Your bank account is empty.\n".to_string(),
        Err(_) => return "Usage: withdraw <amount | all>\n".to_string(),
    };
    if !state.world.object_registry.contains_key(CREDIT_CHIP_ID) {
        return "The banking terminal is offline (missing credit_chip template).\n".to_string();
    }
    let Some(p) = state.players.get_mut(&client_id) else { return String::new() };
    if p.bank_balance < amount {
        return format!("You only have {bank} cr in the bank.\n");
    }
    p.bank_balance -= amount;
    add_credits(p, amount);
    format!("{{G}}Withdrew {amount} cr.{{/}} Bank balance: {{Y}}{} cr{{/}} (carried: {{Y}}{} cr{{/}}).\n",
        p.bank_balance, carried_credits(p))
}

pub(super) fn cmd_list(client_id: u32, state: &GameState) -> String {
    let Some((loc, carried)) = state.players.get(&client_id).map(|p| (p.core.location, carried_credits(p))) else {
        return String::new();
    };
    let (shop, keeper) = match shop_here(loc, state) {
        Ok(s) => s,
        Err(msg) => return msg.to_string(),
    };
    if shop.inventory.is_empty() {
        return "This shop currently has nothing for sale.\n".to_string();
    }
    let header = match keeper {
        Some(name) => format!("For Sale — {name}"),
        None => "For Sale".to_string(),
    };
    let mut out = format!(
        "{{W}}{header}{{/}} {{K}}[buy {:.1}x · sell {:.0}%]{{/}}\n{{K}}{}{{/}}\n",
        shop.buy_markup, shop.sell_markdown * 100.0, "─".repeat(52)
    );
    for (i, tid) in shop.inventory.iter().enumerate() {
        let Some(tmpl) = state.world.object_registry.get(tid) else { continue };
        let price = shop.buy_price(tmpl.value);
        out.push_str(&format!("  {{c}}{:>2}.{{/}} {:<32} {{Y}}{:>5} cr{{/}}\n", i + 1, tmpl.short, price));
    }
    out.push_str(&format!("\n{{c}}Your credits:{{/}} {{Y}}{carried} cr{{/}}   Use {{y}}buy <item>{{/}}, {{y}}sell <item>{{/}}, {{y}}value <item>{{/}}.\n"));
    out
}

pub(super) fn cmd_value(target: &str, client_id: u32, state: &GameState) -> String {
    let Some(p) = state.players.get(&client_id) else { return String::new() };
    let (shop, _) = match shop_here(p.core.location, state) {
        Ok(s) => s,
        Err(msg) => return msg.to_string(),
    };
    let reg = &state.world.object_registry;
    let Some(idx) = best_match(p.inventory.iter(), target, reg) else {
        return format!("You aren't carrying any '{target}'.\n");
    };
    let obj = &p.inventory[idx];
    let Some(tmpl) = reg.get(&obj.template_id) else { return String::new() };
    if obj.template_id == CREDIT_CHIP_ID {
        return format!("A credit chip is worth {{Y}}1 cr{{/}} each (you carry {{Y}}{} cr{{/}}).\n", carried_credits(p));
    }
    if tmpl.is_quest() || tmpl.flags.contains(&ObjectFlag::NoSell) || tmpl.flags.contains(&ObjectFlag::Bonded) {
        return format!("The shop won't buy {}.\n", tmpl.short);
    }
    let price = shop.sell_price(tmpl.value);
    format!("The shop would pay {{Y}}{price} cr{{/}} for {} (base value {} cr).\n", tmpl.short, tmpl.value)
}

pub(super) fn cmd_buy(target: &str, client_id: u32, state: &mut GameState) -> String {
    let Some((loc, carried)) = state.players.get(&client_id).map(|p| (p.core.location, carried_credits(p))) else {
        return String::new();
    };
    let (shop, _) = match shop_here(loc, state) {
        Ok(s) => s,
        Err(msg) => return msg.to_string(),
    };
    let t = target.trim().to_lowercase();
    let tid = if let Ok(num) = t.parse::<usize>()
        && num >= 1
        && num <= shop.inventory.len()
    {
        shop.inventory[num - 1].clone()
    } else {
        let found = shop.inventory.iter().find(|id| {
            state.world.object_registry.get(*id)
                .is_some_and(|tmpl| tmpl.id == t || tmpl.names.iter().any(|n| n.to_lowercase() == t || n.to_lowercase().starts_with(&t)))
        });
        let Some(id) = found else {
            return format!("This shop doesn't sell '{target}'. Try 'list'.\n");
        };
        id.clone()
    };
    let Some(tmpl) = state.world.object_registry.get(&tid).cloned() else {
        return "That item is no longer available.\n".to_string();
    };
    let price = shop.buy_price(tmpl.value);
    if carried < price {
        return format!("You need {{Y}}{price} cr{{/}} for {}, but only carry {{Y}}{carried} cr{{/}}.\n", tmpl.short);
    }
    let item = ObjectInstance::new(&tid);
    let carry = &state.stats_cfg.carrying;
    let reg = &state.world.object_registry;
    let (new_load, limit) = {
        let p = &state.players[&client_id];
        (carry.load(p, reg) + carry.weight_of(&item, reg), carry.limit(p))
    };
    if new_load > limit {
        return format!("{} is too heavy for you to carry.\n", tmpl.short);
    }
    let reg = &state.world.object_registry;
    let Some(p) = state.players.get_mut(&client_id) else { return String::new() };
    if !spend_credits(p, price) {
        return format!("You need {{Y}}{price} cr{{/}}.\n");
    }
    super::items::add_stacked(&mut p.inventory, item, reg);
    format!("{{G}}You buy {} for {{Y}}{price} cr{{/}}.{{/}}\n", tmpl.short)
}

pub(super) fn cmd_sell(target: &str, client_id: u32, state: &mut GameState) -> String {
    let Some(loc) = state.players.get(&client_id).map(|p| p.core.location) else { return String::new() };
    let (shop, _) = match shop_here(loc, state) {
        Ok(s) => s,
        Err(msg) => return msg.to_string(),
    };
    let (idx, tmpl_short, base_val, refused) = {
        let p = &state.players[&client_id];
        let reg = &state.world.object_registry;
        let Some(idx) = best_match(p.inventory.iter(), target, reg) else {
            return format!("You aren't carrying any '{target}'.\n");
        };
        let obj = &p.inventory[idx];
        let Some(tmpl) = reg.get(&obj.template_id) else { return String::new() };
        let refused = obj.template_id == CREDIT_CHIP_ID
            || tmpl.is_quest()
            || tmpl.flags.contains(&ObjectFlag::NoSell)
            || tmpl.flags.contains(&ObjectFlag::Bonded);
        (idx, tmpl.short.clone(), tmpl.value, refused)
    };
    if refused {
        return format!("The shop won't buy {tmpl_short}.\n");
    }
    let price = shop.sell_price(base_val);
    if price == 0 {
        return format!("{tmpl_short} isn't worth enough for the shop to buy.\n");
    }
    if !state.world.object_registry.contains_key(CREDIT_CHIP_ID) {
        return "The shop cannot pay out right now (missing credit_chip template).\n".to_string();
    }
    let Some(p) = state.players.get_mut(&client_id) else { return String::new() };
    if p.inventory[idx].quantity > 1 {
        p.inventory[idx].quantity -= 1;
    } else {
        p.inventory.remove(idx);
    }
    add_credits(p, price);
    format!("{{G}}You sell {tmpl_short} for {{Y}}{price} cr{{/}}.{{/}}\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::test_support::*;
    use crate::world::object::{ObjectCategory, ObjectTemplate};

    fn setup_economy_state() -> GameState {
        let mut s = make_state();
        let chip = ObjectTemplate {
            id: CREDIT_CHIP_ID.into(), names: vec!["chip".into(), "credits".into()],
            short: "a credit chip".into(), room_look: "A chip.".into(), description: "Credits.".into(),
            look: None, read: None, category: ObjectCategory::Currency,
            weight: Default::default(), volume: Default::default(), material: Default::default(),
            flags: vec![ObjectFlag::Stackable], value: 1, equip_slot: None, health_restore: 0,
            consume_message: None, treatment: None, study: None, teaches: None,
            capacity: 0, state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
        };
        let ration = ObjectTemplate {
            id: "ration".into(), names: vec!["ration".into()],
            short: "a ration bar".into(), room_look: "A ration.".into(), description: "Food.".into(),
            look: None, read: None, category: ObjectCategory::Consumable,
            weight: Default::default(), volume: Default::default(), material: Default::default(),
            flags: vec![ObjectFlag::Stackable], value: 10, equip_slot: None, health_restore: 10,
            consume_message: None, treatment: None, study: None, teaches: None,
            capacity: 0, state_lines: None, permanence: None, minimum_stage: None,
            connects_to_room: None, direction: None, coherence_driven: false, persist_state: false,
        };
        s.world.object_registry.insert(CREDIT_CHIP_ID.into(), chip);
        s.world.object_registry.insert("ration".into(), ration);
        let r = s.world.get_room_mut(ROOM_ID).unwrap();
        r.bank = true;
        r.shop = Some(Shop { buy_markup: 1.5, sell_markdown: 0.4, inventory: vec!["ration".into()], automated: true });
        s.players.get_mut(&CLIENT).unwrap().core.location = PlayerLocation::room(ROOM_ID);
        s
    }

    #[test]
    fn chips_bank_deposit_and_withdraw_round_trip() {
        let mut s = setup_economy_state();
        add_credits(s.players.get_mut(&CLIENT).unwrap(), 50);
        assert_eq!(carried_credits(&s.players[&CLIENT]), 50);

        let dep = cmd_deposit("30", CLIENT, &mut s);
        assert!(dep.contains("Deposited 30 cr"), "{dep}");
        assert_eq!(carried_credits(&s.players[&CLIENT]), 20);
        assert_eq!(s.players[&CLIENT].bank_balance, 30);

        let wd = cmd_withdraw("all", CLIENT, &mut s);
        assert!(wd.contains("Withdrew 30 cr"), "{wd}");
        assert_eq!(carried_credits(&s.players[&CLIENT]), 50);
        assert_eq!(s.players[&CLIENT].bank_balance, 0);
    }

    #[test]
    fn shop_list_buy_value_and_sell_work() {
        let mut s = setup_economy_state();
        add_credits(s.players.get_mut(&CLIENT).unwrap(), 20);
        assert!(cmd_list(CLIENT, &s).contains("a ration bar"));

        let bought = cmd_buy("ration", CLIENT, &mut s);
        assert!(bought.contains("15 cr"), "{bought}");
        assert_eq!(carried_credits(&s.players[&CLIENT]), 5);
        assert!(cmd_value("ration", CLIENT, &s).contains("4 cr"));

        let sold = cmd_sell("ration", CLIENT, &mut s);
        assert!(sold.contains("4 cr"), "{sold}");
        assert_eq!(carried_credits(&s.players[&CLIENT]), 9);
    }

    #[test]
    fn non_automated_room_shop_requires_npc_and_npc_shop_works() {
        let mut s = setup_economy_state();
        s.world.get_room_mut(ROOM_ID).unwrap().shop.as_mut().unwrap().automated = false;
        assert!(cmd_list(CLIENT, &s).contains("no one here to run the shop"));

        let clerk: crate::world::npc_template::NpcTemplate = serde_json::from_value(serde_json::json!({
            "id": "clerk", "name": "Hollis", "names": ["hollis"], "short": "Hollis",
            "room_look": "Hollis stands here.", "description": "Clerk.",
            "home_room": ROOM_ID, "greeting": "Hi.", "fallback": "What?",
            "shop": { "buy_markup": 1.5, "sell_markdown": 0.4, "inventory": ["ration"] }
        })).unwrap();
        s.world.npc_templates.insert("clerk".into(), clerk);
        s.npcs.push(crate::npcs::NpcInstance {
            id: "clerk".into(), location: PlayerLocation::room(ROOM_ID), equipment: Default::default(),
        });
        let listed = cmd_list(CLIENT, &s);
        assert!(listed.contains("Hollis") && listed.contains("a ration bar"), "{listed}");
    }
}
