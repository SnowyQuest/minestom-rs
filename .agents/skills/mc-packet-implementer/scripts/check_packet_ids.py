#!/usr/bin/env python3
"""Inventory and collision checker for PacketPayload definitions in minestom-protocol."""

from __future__ import annotations

import argparse
import json
import pathlib
import re
import sys
from collections import defaultdict
from dataclasses import asdict, dataclass

IMPL_RE = re.compile(r"impl\s+PacketPayload\s+for\s+(\w+)\s*\{([^}]*)\}", re.S)
PACKET_ID_RE = re.compile(r"const\s+PACKET_ID\s*:\s*i32\s*=\s*(0x[0-9a-fA-F_]+|[0-9_]+)\s*;")
STATE_RE = re.compile(r"const\s+STATE\s*:\s*ConnectionState\s*=\s*ConnectionState::(\w+)\s*;")
STRUCT_RE_TEMPLATE = r"(?:pub(?:\([^)]*\))?\s+)?struct\s+{name}\b"

STATE_ORDER = {
    "Handshake": 0,
    "Status": 1,
    "Login": 2,
    "Configuration": 3,
    "Play": 4,
}


@dataclass(frozen=True)
class PacketEntry:
    state: str
    direction: str
    packet_id: int
    name: str
    file: str
    line: int
    is_test: bool


def find_repo_root() -> pathlib.Path:
    here = pathlib.Path(__file__).resolve()
    for parent in [pathlib.Path.cwd(), *here.parents]:
        if (parent / "crates" / "minestom-protocol" / "src").is_dir():
            return parent
    raise FileNotFoundError("Could not locate crates/minestom-protocol/src from cwd or script path")


def infer_direction(lines: list[str], struct_name: str) -> str:
    struct_re = re.compile(STRUCT_RE_TEMPLATE.format(name=re.escape(struct_name)))
    for idx, line in enumerate(lines):
        if struct_re.search(line):
            doc_lines: list[str] = []
            k = idx - 1
            while k >= 0:
                stripped = lines[k].strip()
                if stripped.startswith("///") or stripped.startswith("#["):
                    if stripped.startswith("///"):
                        doc_lines.append(stripped)
                    k -= 1
                elif not stripped:
                    break
                else:
                    break
            doc_text = " ".join(reversed(doc_lines)).lower()
            has_clientbound = "clientbound" in doc_text
            has_serverbound = "serverbound" in doc_text or "client -> server" in doc_text
            if has_clientbound and not has_serverbound:
                return "clientbound"
            if has_serverbound and not has_clientbound:
                return "serverbound"
            break

    if struct_name.startswith("Client") or struct_name in {
        "HandshakePacket",
        "StatusRequestPacket",
        "StatusPingRequestPacket",
    }:
        return "serverbound"
    return "clientbound"


def first_cfg_test_line(text: str) -> int | None:
    match = re.search(r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]", text)
    if not match:
        return None
    return text[: match.start()].count("\n") + 1


def collect_packets(protocol_src: pathlib.Path) -> list[PacketEntry]:
    entries: list[PacketEntry] = []
    for path in sorted(protocol_src.rglob("*.rs")):
        text = path.read_text(encoding="utf-8")
        lines = text.splitlines()
        test_start = first_cfg_test_line(text)
        rel_path = path.relative_to(protocol_src.parent.parent.parent).as_posix()

        for match in IMPL_RE.finditer(text):
            name = match.group(1)
            body = match.group(2)
            id_match = PACKET_ID_RE.search(body)
            state_match = STATE_RE.search(body)
            if not id_match or not state_match:
                continue

            packet_id = int(id_match.group(1), 0)
            state = state_match.group(1)
            line_num = text[: match.start()].count("\n") + 1
            is_test = test_start is not None and line_num >= test_start
            direction = infer_direction(lines, name)

            entries.append(
                PacketEntry(
                    state=state,
                    direction=direction,
                    packet_id=packet_id,
                    name=name,
                    file=rel_path,
                    line=line_num,
                    is_test=is_test,
                )
            )

    entries.sort(key=lambda e: (STATE_ORDER.get(e.state, 99), e.direction, e.packet_id, e.name))
    return entries


def find_collisions(entries: list[PacketEntry]) -> dict[tuple[str, str, int], list[PacketEntry]]:
    groups: dict[tuple[str, str, int], list[PacketEntry]] = defaultdict(list)
    for entry in entries:
        if not entry.is_test:
            groups[(entry.state, entry.direction, entry.packet_id)].append(entry)
    return {key: items for key, items in groups.items() if len(items) > 1}


def print_table(entries: list[PacketEntry], collisions: dict[tuple[str, str, int], list[PacketEntry]]) -> None:
    counts: dict[tuple[str, str], int] = defaultdict(int)
    for e in entries:
        if not e.is_test:
            counts[(e.state, e.direction)] += 1

    print(f"Total production PacketPayload structs: {sum(counts.values())}")
    for (state, direction), count in sorted(
        counts.items(), key=lambda kv: (STATE_ORDER.get(kv[0][0], 99), kv[0][1])
    ):
        print(f"  - {state:13s} {direction:11s}: {count}")

    print("\n| State | Direction | ID | Packet | Location |")
    print("|---|---|---:|---|---|")
    for e in entries:
        if e.is_test:
            continue
        print(f"| {e.state} | {e.direction} | `0x{e.packet_id:02X}` ({e.packet_id}) | `{e.name}` | `{e.file}:{e.line}` |")

    if collisions:
        print("\nDUPLICATE PACKET ID COLLISIONS DETECTED:")
        for (state, direction, pid), items in sorted(collisions.items()):
            names = ", ".join(f"{item.name} ({item.file}:{item.line})" for item in items)
            print(f"  - {state} {direction} 0x{pid:02X}: {names}")


def main() -> int:
    parser = argparse.ArgumentParser(
        description="List PacketPayload definitions and verify there are no (state, direction, id) collisions."
    )
    parser.add_argument(
        "--state",
        choices=list(STATE_ORDER),
        help="Filter output to a single ConnectionState",
    )
    parser.add_argument(
        "--format",
        choices=["table", "json"],
        default="table",
        help="Output format (default: table)",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Exit non-zero if duplicate (state, direction, packet_id) collisions are found",
    )
    args = parser.parse_args()

    repo_root = find_repo_root()
    entries = collect_packets(repo_root / "crates" / "minestom-protocol" / "src")
    if args.state:
        entries = [e for e in entries if e.state == args.state]

    collisions = find_collisions(entries)
    if args.format == "json":
        payload = {
            "total": sum(1 for e in entries if not e.is_test),
            "packets": [asdict(e) for e in entries if not e.is_test],
            "collisions": [
                {
                    "state": state,
                    "direction": direction,
                    "packet_id": pid,
                    "packets": [asdict(i) for i in items],
                }
                for (state, direction, pid), items in sorted(collisions.items())
            ],
        }
        print(json.dumps(payload, indent=2))
    else:
        print_table(entries, collisions)

    return 1 if (args.check and collisions) else 0


if __name__ == "__main__":
    sys.exit(main())
