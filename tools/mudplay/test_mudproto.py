"""Tests for the mudplay telnet parser. Run: python3 -m unittest discover tools/mudplay"""

import unittest

from mudproto import (DO, GMCP, IAC, NAWS, SB, SE, WILL, WONT, Parser, gmcp_frame, naws_frame,
                      state_key)


def sub(name: str, data: str = "") -> bytes:
    body = f"{name} {data}" if data else name
    return bytes([IAC, SB, GMCP]) + body.encode() + bytes([IAC, SE])


class ParserTests(unittest.TestCase):
    def test_text_passes_and_ansi_and_crlf_are_cleaned(self):
        text, gmcp, replies = Parser().feed(b"\x1b[1;32mHello\x1b[0m\r\nthere\r\n")
        self.assertEqual((text, gmcp, replies), ("Hello\nthere\n", [], b""))

    def test_gmcp_is_taken_out_of_the_text(self):
        text, gmcp, _ = Parser().feed(b"a" + sub("Char.Vitals", '{"hp": 5}') + b"b")
        self.assertEqual(text, "ab")
        self.assertEqual(gmcp, [("Char.Vitals", {"hp": 5})])

    def test_a_subnegotiation_split_across_chunks(self):
        frame = sub("Room.Info", '{"num": 26}')
        p = Parser()
        first = p.feed(b"x" + frame[:7])
        second = p.feed(frame[7:] + b"y")
        self.assertEqual((first[0], first[1]), ("x", []))
        self.assertEqual((second[0], second[1]), ("y", [("Room.Info", {"num": 26})]))

    def test_iac_split_and_escaped_iac(self):
        p = Parser()
        self.assertEqual(p.feed(b"a" + bytes([IAC]))[0], "a")
        text, _, replies = p.feed(bytes([WILL, GMCP]) + b"b")
        self.assertEqual(text, "b")
        self.assertTrue(replies.startswith(bytes([IAC, DO, GMCP])), "accepts GMCP")
        self.assertIn(b"Core.Supports.Set", replies)

    def test_utf8_split_across_chunks(self):
        dash = "—".encode()
        p = Parser()
        self.assertEqual(p.feed(b"Bluff Path " + dash[:1])[0], "Bluff Path ")
        self.assertEqual(p.feed(dash[1:] + b" Upper")[0], "— Upper")

    def test_ansi_split_across_chunks(self):
        p = Parser()
        self.assertEqual(p.feed(b"red: \x1b[1;3")[0], "red: ")
        self.assertEqual(p.feed(b"1mword\x1b[0m")[0], "word")

    def test_naws_is_answered_with_a_tall_window_and_other_options_refused(self):
        _, _, replies = Parser().feed(bytes([IAC, DO, NAWS, IAC, DO, 24]))
        self.assertEqual(replies, bytes([IAC, WILL, NAWS]) + naws_frame(120, 200) + bytes([IAC, WONT, 24]))

    def test_naws_doubles_a_255_byte(self):
        self.assertEqual(naws_frame(255, 1), bytes([IAC, SB, NAWS, 0, 255, 255, 0, 1, IAC, SE]))

    def test_gmcp_frame(self):
        self.assertEqual(gmcp_frame("Core.Ping", None), bytes([IAC, SB, GMCP]) + b"Core.Ping" + bytes([IAC, SE]))

    def test_lists_sent_once_per_location_or_group_are_kept_apart(self):
        self.assertEqual(state_key("Char.Items.List", {"location": "inv", "items": []}), "Char.Items.List inv")
        self.assertEqual(state_key("Char.Items.List", {"location": "room"}), "Char.Items.List room")
        self.assertEqual(state_key("Char.Skills.List", {"group": "Body"}), "Char.Skills.List Body")
        self.assertEqual(state_key("Char.Skills.Info", {"group": "Body", "skill": "Conditioning"}),
                         "Char.Skills.Info Body / Conditioning")
        self.assertEqual(state_key("Char.Vitals", {"hp": 1}), "Char.Vitals")


if __name__ == "__main__":
    unittest.main()
