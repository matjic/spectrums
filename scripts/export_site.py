"""Build the public static site using a frozen local serve-db archive.

Run as python3 -m scripts.export_site OUTPUT. Only publish OUTPUT after success.
"""
import argparse
import json
from pathlib import Path
from shutil import copyfile
from time import monotonic

from scripts import (export_maps, static_analysis, static_archive, static_historical,
                     static_history, static_ideas, static_panels, static_presets,
                     static_shell, static_topic_data)


def export(output, fetch=export_maps.read, *, resume=False, sample=False):
    if output.exists():
        raise FileExistsError(output)
    stage = output.with_name(output.name + ".building")
    state = stage / ".progress"
    first, last = (118, 118) if sample else (1, export_maps.LAST_CONGRESS)
    settings = {"sample": sample, "last_congress": export_maps.LAST_CONGRESS}
    if resume:
        progress = json.loads(state.read_text())
        if progress["settings"] != settings:
            raise ValueError("Use the same build options and Congress range when resuming, or start a fresh export")
    else:
        stage.mkdir(parents=True)
        progress = {"settings": settings, "done": []}
        state.write_text(json.dumps(progress))

    def step(key, function, *args):
        if key in progress["done"]:
            return
        print(f"Building {key}", flush=True)
        started = monotonic()
        function(stage, *args, fetch)
        progress["done"].append(key)
        temporary = state.with_suffix(".tmp")
        temporary.write_text(json.dumps(progress))
        temporary.replace(state)
        print(f"Finished {key} in {monotonic() - started:.1f}s", flush=True)

    # Check for the opt-in export routes before starting the costly full build.
    fetch("/_static/ideas/members")
    sets = export_maps.export(stage, first, last, not sample, fetch, resume=True)
    for chamber in ("house", "senate"):
        for types in sets:
            step(f"history/{chamber}/{types}", static_history.export, chamber, types)
        step(f"panels/{chamber}", static_panels.export, chamber, first, last)
        step(f"topics/{chamber}", static_topic_data.export, chamber, 107, export_maps.LAST_CONGRESS)
        if not sample:
            step(f"historical/{chamber}", static_historical.export, chamber, first, last)
    step("presets", static_presets.export)
    if not sample:
        step("archive", static_archive.export)
        step("analysis", static_analysis.export)
        step("ideas", static_ideas.export)
    step("shell", static_shell.export)
    for module in (Path(__file__).resolve().parents[1] / "src").glob("topic-*.mjs"):
        copyfile(module, stage / module.name)
    page = stage / "archive/spectrum.html"
    html = page.read_text().replace("<html ", '<html data-static="1" ', 1)
    (stage / "archive/spectrum/index.html").write_text(html)
    page.unlink()
    # The completion marker is outside the public data paths.
    state.unlink()
    stage.rename(output)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--resume", action="store_true", help="resume the same frozen archive build")
    parser.add_argument("--sample", action="store_true",
                        help="test only: 118th passage/all maps and panels, no archive or bill records")
    args = parser.parse_args()
    export(args.output, resume=args.resume, sample=args.sample)
