import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from urllib.parse import parse_qs, urlsplit

from scripts.export_site import export


def fixture(path):
    url = urlsplit(path)
    params = {key: values[0] for key, values in parse_qs(url.query).items()}
    if url.path == "/archive/spectrum":
        return (Path(__file__).parents[1] / "src/spectrum.html").read_bytes()
    if url.path == "/archive/spectrum.json":
        data = dict(chamber=params["chamber"], members=[], axes=[])
    elif url.path == "/archive/spectrum/history.json":
        data = [dict(congress=n, members=[]) for n in range(107, 121)]
    elif url.path == "/archive/spectrum/topic-data.json":
        data = dict(bills=[], people=[], roster=[])
    elif url.path == "/archive/spectrum/topics.json":
        data = dict(subjects=[], measures=[])
    elif url.path.startswith("/archive/groups/"):
        data = dict(committees=[], leadership=[], caucuses=[])
    elif url.path == "/archive/spectrum/validation.json":
        data = dict(params, periods=[])
    elif "." not in url.path:
        return b'<html lang="en"></html>'
    else:
        data = {}
    return json.dumps(data).encode()


class SiteExport(unittest.TestCase):
    def test_rejects_resume_with_topics_built_through_119(self):
        with TemporaryDirectory() as tmp:
            output = Path(tmp) / "public"
            stage = output.with_name("public.building")
            stage.mkdir()
            (stage / ".progress").write_text(json.dumps({
                "settings": {"sample": False},
                "done": ["topics/house", "presets"],
            }))
            with self.assertRaisesRegex(ValueError, "same build options"):
                export(output, fixture, resume=True)
            self.assertFalse(output.exists())

    def test_resume_after_interruption_and_publish_once(self):
        with TemporaryDirectory() as tmp:
            output = Path(tmp) / "public"

            def interrupted(path):
                if "/history.json" in path:
                    raise ConnectionError()
                return fixture(path)

            with self.assertRaises(ConnectionError):
                export(output, interrupted, sample=True)
            self.assertFalse(output.exists())

            def resume(path):
                if "/spectrum.json?" in path and "topic=" not in path:
                    self.fail("Repeated a finished map request")
                if "/groups/" in path:
                    self.assertIn("/archive/groups/118?", path)
                return fixture(path)

            with self.assertRaises(ValueError):
                export(output, resume, resume=True)
            export(output, resume, sample=True, resume=True)
            html = (output / "archive/spectrum/index.html").read_text()
            self.assertIn('data-static="1"', html)
            self.assertTrue((output / "topic-worker.mjs").is_file())
            self.assertTrue((output / "maps/senate/passage/118/raw.json").is_file())
            for chamber in ("house", "senate"):
                self.assertTrue((output / f"data/topics/{chamber}/120.json").is_file())
                self.assertTrue((output / f"data/topics/presets/health/{chamber}/120/sign.json").is_file())
            self.assertFalse((output / ".progress").exists())
            with self.assertRaises(FileExistsError):
                export(output, fixture, sample=True)
