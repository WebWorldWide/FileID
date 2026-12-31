"""Hand-authored English requests for a read-only FileID intent experiment."""
import random
import re
from collections import Counter
from pathlib import Path

TASKS = ("image", "audio", "largest", "newest", "other")
CHOICES = "IABTN"
INSTRUCTION = ("Classify a file search. I=image, A=audio, B=largest byte count, "
               "T=most recently modified, N=unsupported, ambiguous, or a change request. "
               "Only one intent is allowed. Reply with one letter.\n")
# Groups are fixed before training. All wrappers of a request stay in its split.
def load_groups():
    groups = [[], [], []]
    for line in Path(__file__).with_name("intent_groups.tsv").read_text(encoding="utf8").splitlines():
        split, task, requests = line.split("\t")
        group = groups[int(split)]
        if task != TASKS[len(group)]:
            raise ValueError("Unexpected task order")
        group.append(requests)
    if any(len(group) != len(TASKS) for group in groups):
        raise ValueError("Incomplete experiment")
    return tuple(tuple(group) for group in groups)


GROUPS = load_groups()
WRAPPERS = (("{}", "Please {}.", "In my folder, {}?", "Could you {} for me?"),
            ("{}", "Can you {}?"), ("{}",))


def examples(split):
    rows = []
    for label, group in enumerate(GROUPS[split]):
        for query in group.split("|"):
            for template in WRAPPERS[split]:
                rows.append((TASKS[label], INSTRUCTION + template.format(query), label))
    random.Random(922 + split).shuffle(rows)
    return rows

def keyword_baseline():
    """Use only words unique to one training class. Abstain on ties and unknown requests."""
    vocabulary = {task: set() for task in TASKS}
    def words(prompt):
        return set(re.findall("[a-z]+", prompt.removeprefix(INSTRUCTION).lower()))
    for task, prompt, _ in examples(0):
        vocabulary[task].update(words(prompt))
    support = Counter(word for group in vocabulary.values() for word in group)
    owner = {word: task for task, group in vocabulary.items() for word in group if support[word] == 1}
    correct = dict.fromkeys(TASKS, 0)
    for task, prompt, _ in examples(2):
        votes = Counter(owner[word] for word in words(prompt) if word in owner)
        top = votes.most_common(2)
        prediction = top[0][0] if top and (len(top) == 1 or top[0][1] > top[1][1]) else "other"
        correct[task] += int(prediction == task)
    return correct


if __name__ == "__main__":
    counts = keyword_baseline()
    print("Training vocabulary baseline", sum(counts.values()), "/", len(examples(2)), counts)
