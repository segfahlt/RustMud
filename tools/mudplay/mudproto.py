"""The telnet side of mudplay, with no I/O: turns the bytes the gateway sends
into text, GMCP messages and replies to option negotiation, across chunk
boundaries."""

import codecs
import json
import re

IAC, DONT, DO, WONT, WILL, SB, SE = 255, 254, 253, 252, 251, 250, 240
GMCP, NAWS = 201, 31
ANSI = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]")
# An escape sequence cut off at the end of a chunk: kept for the next one.
ANSI_TAIL = re.compile(r"\x1b(\[[0-9;?]*)?$")
# What the agent asks the game to send over GMCP.
SUPPORTS = ["Char 1", "Char.Skills 1", "Char.Items 1", "Room 1", "Comm.Channel 1"]
# The window reported to the gateway: wide, and tall so the pager pages rarely.
WIDTH, HEIGHT = 120, 200


def gmcp_frame(name: str, value) -> bytes:
    body = name if value is None else f"{name} {json.dumps(value)}"
    return bytes([IAC, SB, GMCP]) + body.encode() + bytes([IAC, SE])


def naws_frame(width: int, height: int) -> bytes:
    size = bytearray()
    for b in width.to_bytes(2, "big") + height.to_bytes(2, "big"):
        size += bytes([b, b]) if b == IAC else bytes([b])
    return bytes([IAC, SB, NAWS]) + bytes(size) + bytes([IAC, SE])


class Parser:
    """Feed it chunks; each call returns (text, gmcp, replies): the visible
    text, the GMCP messages as (name, value) pairs, and bytes to send back."""

    def __init__(self):
        self.pending = b""
        self.decoder = codecs.getincrementaldecoder("utf-8")("replace")
        self.ansi_tail = ""

    def feed(self, data: bytes) -> tuple[str, list[tuple[str, object]], bytes]:
        buf = self.pending + data
        out = bytearray()
        gmcp: list[tuple[str, object]] = []
        replies = bytearray()
        i = 0
        while i < len(buf):
            b = buf[i]
            if b != IAC:
                out.append(b)
                i += 1
                continue
            if i + 1 >= len(buf):
                break
            cmd = buf[i + 1]
            if cmd == IAC:
                out.append(IAC)
                i += 2
            elif cmd in (DO, DONT, WILL, WONT):
                if i + 2 >= len(buf):
                    break
                replies += self._negotiate(cmd, buf[i + 2])
                i += 3
            elif cmd == SB:
                end = buf.find(bytes([IAC, SE]), i)
                if end < 0:
                    break
                msg = self._gmcp(buf[i + 2:end])
                if msg:
                    gmcp.append(msg)
                i = end + 2
            else:
                i += 2
        self.pending = buf[i:]
        text = self.ansi_tail + self.decoder.decode(bytes(out))
        tail = ANSI_TAIL.search(text)
        self.ansi_tail = tail.group(0) if tail else ""
        if tail:
            text = text[:tail.start()]
        text = ANSI.sub("", text).replace("\r\n", "\n").replace("\r", "")
        return text, gmcp, bytes(replies)

    @staticmethod
    def _negotiate(cmd: int, opt: int) -> bytes:
        if cmd == WILL and opt == GMCP:
            return (bytes([IAC, DO, GMCP]) + gmcp_frame("Core.Hello", {"client": "mudplay", "version": "1"})
                    + gmcp_frame("Core.Supports.Set", SUPPORTS))
        if cmd == DO and opt == NAWS:
            return bytes([IAC, WILL, NAWS]) + naws_frame(WIDTH, HEIGHT)
        if cmd == DO:
            return bytes([IAC, WONT, opt])
        return b""

    @staticmethod
    def _gmcp(body: bytes) -> tuple[str, object] | None:
        if not body or body[0] != GMCP:
            return None
        name, _, raw = body[1:].decode("utf-8", "replace").partition(" ")
        try:
            value = json.loads(raw) if raw else None
        except json.JSONDecodeError:
            value = raw
        return name, value


# GMCP messages that are events rather than state: kept in order, not overwritten.
EVENTS = ("Comm.Channel.Text", "Comm.Channel", "Room.AddPlayer", "Room.RemovePlayer",
          "Char.Items.Add", "Char.Items.Remove", "Char.Items.Update")


def state_key(name: str, value) -> str:
    """Where a GMCP message is kept in the state: messages sent once per item
    list, skill group or skill are kept apart instead of overwriting each other."""
    v = value if isinstance(value, dict) else {}
    if name == "Char.Items.List" and "location" in v:
        return f"{name} {v['location']}"
    if name == "Char.Skills.List" and "group" in v:
        return f"{name} {v['group']}"
    if name == "Char.Skills.Info" and "group" in v:
        return f"{name} {v['group']} / {v.get('skill', '')}"
    return name
