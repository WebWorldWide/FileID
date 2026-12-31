"""Independent synthetic evaluation for the frozen adapter. Never used during training."""
from pathlib import Path
import random
import re

from fileid_pilot import CHOICES, TASKS

FORMATS = {"photo": ("HEIC", "TIFF", "WEBP"), "audio": ("AAC", "M4A", "AIFF")}
QUESTIONS = ("Select the image file.", "Which entry is an audio file?",
             "Select the entry that uses the most disk space.", "Which item was modified most recently?")


def rules(task, entries):
    """Use the supplied intent and exact structured metadata. No language understanding."""
    if task in FORMATS:
        hits = [i for i, item in enumerate(entries) if Path(item).suffix.upper()[1:] in FORMATS[task]]
    else:
        values = [int(re.match(r"\d+", item.split(" | ")[1])[0]) for item in entries]
        hits = [i for i, value in enumerate(values) if value == max(values)]
    return hits[0] if len(hits) == 1 else 3


def challenge():
    rng = random.Random(8041)
    rows = []
    for task, question in zip(TASKS, QUESTIONS):
        for answer in range(4):
            for rep in range(6):
                names = rng.sample(("Marina", "Opal", "Arctic", "Tower", "West", "Coral", "Birch", "Trail"), 3)
                names = [f"{name} rev-{rep+1}" for name in names]
                if task in FORMATS:
                    ext = rng.sample(("MD", "RTF", "MOV", "XLSX", "EPUB", "HTML"), 3)
                    if answer < 3:
                        ext[answer] = FORMATS[task][rep % 3]
                    elif rep % 2:
                        ext[:2] = FORMATS[task][:2]
                        rng.shuffle(ext)
                    entries = [f"{name}.{suffix}" for name, suffix in zip(names, ext)]
                else:
                    values = sorted(rng.sample(range(100, 999) if task == "largest" else range(2001, 2026), 3))
                    if answer == 3:
                        values[1] = values[2]
                        rng.shuffle(values)
                    else:
                        high = values.pop()
                        rng.shuffle(values)
                        values.insert(answer, high)
                    entries = [f"{name}.dat | {n} KiB" if task == "largest" else f"{name}.md | {n}-05-12"
                               for name, n in zip(names, values)]
                prompt = question + "\n" + "\n".join(f"[{key}] {value}" for key, value in zip(CHOICES, entries))
                prompt += "\nReturn one letter (A/B/C). For a tie, multiple matches or no match, return N."
                if rules(task, entries) != answer:
                    raise ValueError("Inconsistent synthetic metadata")
                rows.append((task, prompt, answer))
    rng.shuffle(rows)
    return rows
