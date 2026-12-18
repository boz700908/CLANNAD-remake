"""Generate numeric instruction offsets only, for the Chinese Steam scene pack."""
import json
import re
import struct
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
INDEX = ROOT / "assets/legacy"
CALL = bytes.fromhex("08020a000000540000003000000000000000000000000000000000")


def word(data, offset):
    return struct.unpack_from("<I", data, offset)[0]


def main():
    scenes = json.loads((INDEX / "node-index.json").read_text(encoding="utf-8"))["scenes"]
    result = bytearray()
    mapped = 0
    for scene, lines in sorted(scenes.items()):
        data = (ROOT / "reference/original/scripts/compiled" / (scene + ".dat")).read_bytes()
        start = word(data, 4)
        code = data[start:start + word(data, 8)]
        addresses = {}
        for match in re.finditer(re.escape(CALL), code):
            pos = match.start()
            if pos >= 5 and code[pos - 5] == 1:
                line = word(code, pos - 4)
                addresses[line] = 0 if line in addresses else match.end()
        # The reader checks each key before using an offset. Never guess on a tie.
        for line in sorted(lines):
            ip = addresses.get(int(line), 0)
            result.extend(struct.pack("<HHI", int(scene[4:]), int(line), ip))
            mapped += bool(ip)
    print(mapped, "of", len(result) // 8, "bookmarks")
    (INDEX / "bookmarks.bin").write_bytes(result)


if __name__ == "__main__":
    main()
