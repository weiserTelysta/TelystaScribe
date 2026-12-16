"""Offline throughput test for batch-export. No API or credentials required."""
from argparse import ArgumentParser
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import time
from zipfile import ZipFile
from xml.etree import ElementTree


def test(binary, books, size):
    with tempfile.TemporaryDirectory(prefix="scribe-stress-") as temporary:
        root = Path(temporary)
        output = root / "result"
        projects = []
        for i in range(books):
            folder = root / f"book-{i}"
            projects.append(folder)
            for page in range(1, size + 1):
                target = folder / "pages" / f"{page:05}"
                target.mkdir(parents=True)
                title = f"## 第{page // 20 + 1}章\n\n" if page % 20 == 1 else ""
                prose = f"第{i+1}册第{page}页。" + ("天光渐明，行人沿溪而上。" * 23)
                if page % 2:
                    prose += "未完待"
                else:
                    prose = "續。" + prose
                (target / "ocr.md").write_text(title + prose, encoding="utf-8")
            # Use no source file. All pages are pre-recognized and dense.
            identity = hashlib.sha256(str(i).encode()).hexdigest()
            metadata = dict(title=f"合成文集 {i+1}", pages=list(range(1, size + 1)),
                            page_count=size, source=str(folder / "offline.pdf"),
                            fingerprint=identity, identity=identity, format=1)
            (folder / "project.json").write_text(json.dumps(metadata), encoding="utf-8")
        started = time.monotonic()
        subprocess.run([binary, "batch-export", output, *projects], check=True)
        elapsed = time.monotonic() - started
        delivered = list(output.glob("*/report.json"))
        assert len(delivered) == books
        for summary in delivered:
            report = json.loads(summary.read_bytes())
            assert report["pages"] == size
            archives = [*summary.parent.glob("*.zip"), *summary.parent.glob("*.epub")]
            assert len(archives) == 3
            for path in archives:
                with ZipFile(path) as z:
                    assert z.testzip() is None
                    if path.suffix == ".epub":
                        nav = ElementTree.fromstring(z.read("EPUB/nav.xhtml"))
                        pages = nav.findall('.//{*}nav[@id="source-pages"]//{*}a')
                        assert [int(p.text) for p in pages] == list(range(1, size+1))
        print(f"已验证 {books} 本合成书，{books * size} 页，{books * 3} 份压缩文件。导出用时 {elapsed:.1f} 秒。")


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--books", type=int, default=20)
    parser.add_argument("--pages", type=int, default=500)
    args = parser.parse_args()
    test(args.binary.resolve(), args.books, args.pages)
