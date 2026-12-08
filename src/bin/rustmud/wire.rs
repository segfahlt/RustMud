use super::*;

pub(super) async fn send(writer: &mut tokio::net::unix::OwnedWriteHalf, msg: GatewayMsg) {
    let mut line = serde_json::to_string(&msg).unwrap();
    line.push('\n');
    let _ = writer.write_all(line.as_bytes()).await;
}

/// Sends every GMCP message due; the gateway drops those a client did not ask for.
pub(super) async fn send_gmcp(state: &mut GameState, writer: &mut tokio::net::unix::OwnedWriteHalf) {
    for (client_id, message, data) in state.take_gmcp() {
        send(writer, GatewayMsg::Gmcp { client_id, message, data }).await;
    }
}

/// Delivers any messages a command queued for players other than the actor
/// (comms channels, room broadcasts) and clears the queue.
pub(super) async fn send_outbox(state: &mut GameState, writer: &mut tokio::net::unix::OwnedWriteHalf) {
    for (client_id, text) in state.take_outbox() {
        send(writer, GatewayMsg::Output { client_id, text }).await;
    }
}
