use serde::{Deserialize, Serialize};

/// Messages flowing gateway → game.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GameMsg {
    /// character_id is Some when the gateway already knows who this socket belongs to
    /// (i.e. the game rebooted but the player stayed connected).
    Connect    { client_id: u32, addr: String, character_id: Option<String> },
    Input      { client_id: u32, line: String },
    Disconnect { client_id: u32 },
    /// The client reported its window size (telnet NAWS); sent again on resize.
    WindowSize { client_id: u32, width: u16, height: u16 },
    /// The client can now receive GMCP messages it could not before; the game
    /// sends the current room (and other state) again.
    GmcpReady  { client_id: u32 },
    /// A GMCP request from the client, such as `Char.Items.Inv`, with its data as JSON text.
    Gmcp       { client_id: u32, message: String, data: String },
}

/// Messages flowing game → gateway.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GatewayMsg {
    Output        { client_id: u32, text: String },
    /// A GMCP message such as `Room.Info`, with its data as JSON text. The
    /// gateway drops it for clients that have not asked for that package.
    Gmcp          { client_id: u32, message: String, data: String },
    Broadcast     { text: String },
    /// Game requests the gateway close this client's TCP connection.
    Disconnect    { client_id: u32 },
    /// Game tells the gateway which character owns this socket, so the gateway
    /// can relay it automatically if the game reboots.
    Authenticated { client_id: u32, character_id: String },
    /// Disconnect every client with a message; gateway stays running.
    DisconnectAll { message: String },
    /// Shut the gateway process down entirely (used for full server shutdown).
    Shutdown,
}
