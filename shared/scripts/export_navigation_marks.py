"""Export scale-independent navigation assets from the approved SVG sheet."""
import argparse
import copy
from pathlib import Path
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "design-preview/media/fileid-marks.svg"
OUTPUT = ROOT / "shared/assets/navigation"
SVG = "http://www.w3.org/2000/svg"
ET.register_namespace("", SVG)


def export():
    sheet = ET.parse(SOURCE).getroot()
    marks = sheet.find(f"{{{SVG}}}g")
    expected = "library favorites people moments describe chat takes duplicates organize tools settings"
    if [g.get("id") for g in marks] != expected.split():
        raise ValueError("Check the navigation order against fileid-icons.js")
    for index, group in enumerate(marks):
        if group.get("transform", "translate(0)") != f"translate({32 * index})":
            raise ValueError("Unexpected icon placement")
        icon = ET.Element(sheet.tag, width="32", height="32", viewBox="0 0 32 32")
        icon.append(copy.deepcopy(sheet.find(f"{{{SVG}}}defs")))
        wrapper = ET.SubElement(icon, marks.tag, marks.attrib)
        mark = copy.deepcopy(group)
        mark.attrib.pop("transform", None)
        wrapper.append(mark)
        ET.indent(icon)
        yield group.get("id") + ".svg", ET.tostring(icon, encoding="unicode") + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    for name, data in export():
        path = OUTPUT / name
        if args.check:
            if not path.exists() or path.read_text(encoding="utf-8") != data:
                raise SystemExit(f"Regenerate {name} with {Path(__file__).name}")
        else:
            OUTPUT.mkdir(parents=True, exist_ok=True)
            path.write_text(data, encoding="utf-8", newline="\n")
