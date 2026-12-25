"""Generate numeric instruction offsets only, for the Chinese Steam scene pack."""
from collections import defaultdict
import json
import re
import struct
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
INDEX = ROOT / "assets/legacy"
CALL = bytes.fromhex("08020a000000540000003000000000000000000000000000000000")
# print($mes(serial, get_scene_name, get_line_no)), as opposed to NL, which
# has the same bookmark command but never prints the dialogue.
PRINT_MES = bytes.fromhex("08020a0000000c00000008020a0000004100007e020a000000")
GET_SCENE = bytes.fromhex("08020a00000083000000")
MES_PAR = bytes.fromhex("08020a0000004400007e020a000000")
PAR_CALL = bytes.fromhex("3000000000020000000a0000000a000000000000000a000000030a000000")


def word(data, offset):
    return struct.unpack_from("<I", data, offset)[0]


def u32(n):
    return struct.pack("<I", n)


def jump_target(data, code, pos, opcode):
    """Resolve a branch through this compiled scene's own label table."""
    if pos + 5 > len(code) or code[pos] != opcode:
        return None
    label = word(code, pos + 1)
    if label < word(data, 32):
        return word(data, word(data, 28) + 4 * label)
    return None


def third_speaker(data, code, pos, dating):
    """seen1518 tests F[136] == 1, then F[136] == 0 on the ELSEIF path."""
    if not code.startswith(b"\x01" + u32(1003), pos):
        return None
    pos += 5
    read_flag = bytes.fromhex("08020a0000001e000000020a000000ffffffff020a0000008800000005")
    for expected in (1, 0):
        test = (read_flag + bytes.fromhex("020a000000") + u32(expected)
                + bytes.fromhex("220a0000000a00000010"))
        if not code.startswith(test, pos):
            return None
        pos += len(test)
        other = jump_target(data, code, pos, 0x12)
        if other is None or not pos + 5 < other < len(code):
            return None
        if expected == dating:
            return pos + 5
        pos = other
    return None


def parallel_address(data, code, scene, line, serials):
    # $mes_par collects all serials before displaying them together. Resume
    # before the first call, never inside the accumulated message.
    rows = range(line, line + len(serials))
    shared_end = scene == "seen1514" and line in (575, 578)
    shared_start = scene == "seen1518" and line in (1001, 1007)
    if shared_end:
        rows = [line, 580]
    elif shared_start:
        rows = [1001, 1002, 1004 if line == 1001 else 1007]
    if len(rows) != len(serials):
        return 0

    for i, (row, serial) in enumerate(zip(rows, serials)):
        last = i == len(rows) - 1
        block = (b"\x01" + u32(row) + MES_PAR + u32(serial)
                 + bytes.fromhex("020a000000") + u32(2 if last else 1) + PAR_CALL)
        if i == 0:
            if code.count(block) != 1:
                return 0
            start = pos = code.index(block)
        elif last and shared_end:
            pos = jump_target(data, code, pos, 0x10)
        elif last and shared_start:
            pos = third_speaker(data, code, pos, line == 1001)
        if pos is None or not code.startswith(block, pos):
            return 0
        pos += len(block)
    return start + 5  # skip the first line marker, leaving an empty VM stack


def resolve(data, code, scene, line, candidates, node):
    source = node["source"]
    if (source["scene"].lower(), source["line"]) != (scene, line):
        return 0
    if not re.fullmatch(r"@db:[0-9]+(?:,[0-9]+){0,2}", node["text"]):
        return 0
    serials = [int(s) for s in node["text"][4:].split(",")]
    if source["text_id"] not in serials:
        return 0
    if len(serials) > 1:
        return 0 if candidates else parallel_address(data, code, scene, line, serials)
    # Even a single remaining marker might be a newline in a changed script.
    prefix = PRINT_MES + u32(serials[0]) + GET_SCENE
    matches = [ip for ip in candidates if code.startswith(prefix, ip)]
    return matches[0] if len(matches) == 1 else 0


def return_addresses():
    """Index only exact FARCALL sites. A scene may have several different callers."""
    steps = json.loads((ROOT / "assets/direction/opening.json").read_text(encoding="utf-8"))["steps"]
    calls = {}
    code = {}
    for cursor, step in enumerate(steps, 1):
        if step["kind"] != "call" or step.get("target") is None or "scene_file" not in step:
            continue
        caller = Path(step["source"]["file"]).stem
        line = step["source"]["line"]
        if caller not in code:
            data = (ROOT / "reference/original/scripts/compiled" / (caller + ".dat")).read_bytes()
            start = word(data, 4)
            code[caller] = data[start:start + word(data, 8)]
        prefix = b"\x01" + struct.pack("<I", line) + bytes.fromhex("08020a000000050000000214000000")
        # The string table index varies. Validate the call signature, including
        # its optional label, and resume immediately before the result is popped.
        label = step.get("entry", 0)
        suffixes = [
            bytes.fromhex("020a000000") + struct.pack("<I", label)
            + bytes.fromhex("3001000000020000000a00000014000000000000000a000000")
        ]
        if label == 0:
            suffixes.append(bytes.fromhex("30000000000100000014000000000000000a000000"))
        signature = b"|".join(map(re.escape, suffixes))
        pattern = re.escape(prefix) + b".{4}(?:" + signature + b")(?=\x03\x0a\x00\x00\x00)"
        matches = list(re.finditer(pattern, code[caller], re.DOTALL))
        if len(matches) != 1:
            raise ValueError(f"Unverified FARCALL at {caller}:{line}")
        calls[cursor] = [caller, line, matches[0].end(), step["scene_file"]]
    (INDEX / "returns.json").write_text(json.dumps(calls, indent=1) + "\n", encoding="utf-8")
    print(len(calls), "return addresses")


def build_bookmarks():
    scenes = json.loads((INDEX / "node-index.json").read_text(encoding="utf-8"))["scenes"]
    story = json.loads((ROOT / "assets/story/opening.json").read_text(encoding="utf-8"))
    nodes = {node["id"]: node for node in story["nodes"]}
    result = bytearray()
    mapped = 0
    for scene, lines in sorted(scenes.items()):
        data = (ROOT / "reference/original/scripts/compiled" / (scene + ".dat")).read_bytes()
        start = word(data, 4)
        code = data[start:start + word(data, 8)]
        addresses = defaultdict(list)
        for match in re.finditer(re.escape(CALL), code):
            pos = match.start()
            if pos >= 5 and code[pos - 5] == 1:
                line = word(code, pos - 4)
                addresses[line].append(match.end())
        # The reader checks each key before using an offset. Never guess on a tie.
        for line, node_id in sorted(lines.items()):
            ip = resolve(data, code, scene, int(line), addresses[int(line)], nodes[node_id])
            result.extend(struct.pack("<HHI", int(scene[4:]), int(line), ip))
            mapped += bool(ip)
    print(mapped, "of", len(result) // 8, "bookmarks")
    (INDEX / "bookmarks.bin").write_bytes(result)


def main():
    build_bookmarks()
    return_addresses()


if __name__ == "__main__":
    main()
