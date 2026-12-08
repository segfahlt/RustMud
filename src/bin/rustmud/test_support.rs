use super::*;

pub(super) fn state_with_player() -> GameState {
    let mut world = World::new();
    let mut zone = rustmud::world::Zone::new(HexCoord::new(0, 0), "Z", "");
    zone.add_area(rustmud::world::Area { id: 1, name: "Here".to_string(), ..Default::default() });
    world.add_zone(zone);
    let mut state = GameState::new(world);
    state.add_player(1, "p", "P", PlayerLocation::area(HexCoord::new(0, 0), 1));
    state
}
