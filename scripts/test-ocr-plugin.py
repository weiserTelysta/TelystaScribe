"""Exercise a separate protocol-1 plugin and interruption with a real 24+ page PDF.

No API calls. Each invocation uses a fresh app data directory and test project.
"""
from pathlib import Path
import argparse
import base64
import json
import os
import subprocess
import sys
import tempfile


def worker():
    """Small example recognizer for protocol tests. Deliberately stops on page 24."""
    for line in sys.stdin.buffer:
        job = json.loads(line)
        page = job["page"]
        assert job["protocol"] == 1
        assert base64.b64decode(job["png"], validate=True).startswith(b"\x89PNG")
        if job["model"] == "partial" and page == 24:
            return
        if job["model"] == "remaining" and page != 24:
            raise ValueError("duplicate page")
        response = dict(protocol=1, page=page, text=f"{job['model']} / {page}",
                        regions=[dict(text=str(page), bounds=[0.1, 0.2, 0.6, 0.3])])
        print(json.dumps(response), flush=True)


def smoke():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("source", type=Path)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        app = root / "state"
        project = root / "book"
        env = dict(os.environ, TELYSTA_DATA_DIR=str(app))

        def cli(*argv, success=True):
            proc = subprocess.run([args.binary.resolve(), *argv], env=env, timeout=240,
                                  capture_output=True, text=True)
            assert (proc.returncode == 0) == success, proc.stderr
            return proc

        manifest = root / "plugin.json"
        manifest.write_text(json.dumps(
            dict(protocol=1, id="fixture", name="Protocol sample", version="1",
                 executable=sys.executable, args=["-I", str(Path(__file__).resolve()), "--worker"],
                 regions=True, models=["partial", "remaining"])))
        cli("plugin-install", manifest)
        cli("plugin-check", "local:fixture:1:partial")
        cli("scan", args.source.resolve(), project, "1-24", "local:fixture:1:partial", success=False)
        pages = project / "pages"
        paths = sorted(pages.glob("*/ocr.md"))
        assert len(paths) == 23
        before = [(path, path.read_bytes(), path.stat().st_mtime_ns) for path in paths]
        (project / "edits").mkdir(exist_ok=True)
        edit = project / "edits/00001.md"
        edit.write_text("保留校对稿", encoding="utf-8")
        (app / "ocr-plugins.json").rename(app / "unavailable.json")
        cli("recognize", project, success=False)
        assert not (project / "ocr/chunk-00000/submission-started").exists()
        cli("plugin-install", manifest)
        cli("recognize", project, "local:fixture:1:remaining")
        for path, data, stamp in before:
            assert path.read_bytes() == data and path.stat().st_mtime_ns == stamp
        assert (pages / "00024/ocr.md").read_text() == "remaining / 24"
        assert edit.read_text(encoding="utf-8") == "保留校对稿"
        (app / "ocr-plugins.json").unlink()
        cli("export-epub", project, root / "offline.epub")
        cli("export-markdown", project, root / "offline.zip")
        print("PASS 23 + 1, missing plugin, preserved edits, model-free offline exports")


if __name__ == "__main__":
    worker() if sys.argv[1:] == ["--worker"] else smoke()
