"""Install the pinned PDFium runtime beside the client executable."""
from hashlib import sha256
from io import BytesIO
from pathlib import Path
import platform
import sys
import tarfile
from urllib.request import urlopen

RELEASE = "chromium/8179"
BUILDS = {
    ("Darwin", "arm64"): ("mac-arm64", "lib/libpdfium.dylib",
                          "44b7c6f55dd33454d0909728bd0adf6c86a8e141b36f07a6b6f50e228e1dfb46"),
    ("Darwin", "x86_64"): ("mac-x64", "lib/libpdfium.dylib",
                           "b29bbfe37efcad5b443fa3556c0485ec96fc1992d5b19d84df49d48fbed1d0d2"),
    ("Windows", "AMD64"): ("win-x64", "bin/pdfium.dll",
                           "836a77c9053f624839c66010cddea7b675628a36b8831d2330178bb169d241b6"),
}

def main():
    host = (platform.system(), platform.machine())
    if host not in BUILDS:
        raise SystemExit(f"Unsupported PDFium target {host}")
    build, library, digest = BUILDS[host]
    destination = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("target/debug")
    url = f"https://github.com/bblanchon/pdfium-binaries/releases/download/{RELEASE}/pdfium-{build}.tgz"
    with urlopen(url, timeout=45) as response:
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
