"""Install the pinned PDFium runtime beside the client executable or into bundle resources."""
from hashlib import sha256
from io import BytesIO
from pathlib import Path
import platform
import sys
import tarfile
from urllib.request import urlopen

RELEASE = "chromium/8179"
BY_TARGET = {
    "mac-arm64": (
        "mac-arm64",
        "lib/libpdfium.dylib",
        "44b7c6f55dd33454d0909728bd0adf6c86a8e141b36f07a6b6f50e228e1dfb46",
    ),
    "mac-x64": (
        "mac-x64",
        "lib/libpdfium.dylib",
        "b29bbfe37efcad5b443fa3556c0485ec96fc1992d5b19d84df49d48fbed1d0d2",
    ),
    "win-x64": (
        "win-x64",
        "bin/pdfium.dll",
        "836a77c9053f624839c66010cddea7b675628a36b8831d2330178bb169d241b6",
    ),
}
HOST_MAP = {
    ("Darwin", "arm64"): "mac-arm64",
    ("Darwin", "x86_64"): "mac-x64",
    ("Windows", "AMD64"): "win-x64",
}


def main():
    args = sys.argv[1:]
    target_key = None
    positional = []
    i = 0
    while i < len(args):
        if args[i] == "--target" and i + 1 < len(args):
            target_key = args[i + 1]
            i += 2
        else:
            positional.append(args[i])
            i += 1

    if target_key is None:
        host = (platform.system(), platform.machine())
        target_key = HOST_MAP.get(host)
        if target_key is None:
            raise SystemExit(f"Unsupported PDFium host {host}")

    if target_key not in BY_TARGET:
        raise SystemExit(f"Unsupported PDFium target {target_key}")

    build, library, digest = BY_TARGET[target_key]
    destination = Path(positional[0]) if positional else Path("target/debug")
    url = f"https://github.com/bblanchon/pdfium-binaries/releases/download/{RELEASE}/pdfium-{build}.tgz"
    with urlopen(url, timeout=60) as response:
        data = response.read(30_000_001)
    if len(data) > 30_000_000 or sha256(data).hexdigest() != digest:
        raise SystemExit("PDFium download checksum mismatch.")
    destination.mkdir(parents=True, exist_ok=True)
    with tarfile.open(fileobj=BytesIO(data)) as archive:
        for source, name in [(library, Path(library).name), ("LICENSE", "PDFium-LICENSE.txt")]:
            stream = archive.extractfile(source)
            if stream is None:
                raise SystemExit(f"Missing {source} in PDFium archive.")
            (destination / name).write_bytes(stream.read())
    print(destination / Path(library).name)


if __name__ == "__main__":
    main()
