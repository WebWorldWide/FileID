"""Hand-authored English requests for a read-only FileID intent experiment."""
import random
import re
from collections import Counter

TASKS = ("image", "audio", "largest", "newest", "other")
CHOICES = "IABTN"
INSTRUCTION = ("Classify a file search. I=image, A=audio, B=largest byte count, "
               "T=most recently modified, N=unsupported, ambiguous, or a change request. "
               "Only one intent is allowed. Reply with one letter.\n")
# Groups are fixed before training. All wrappers of a request stay in its split.
GROUPS = (
    (
        "show my photos|find an image|look for pictures|locate the photograph|filter to JPEGs|select PNG images|return camera shots|which files are images|search for snapshots|show image files|list the photos|find pictures here",
        "show music|list sound files|locate an audio recording|find songs|search for audio|filter to MP3s|select audio tracks|which files contain sound|show WAV files|find the recording|look for a song|return voice memos",
        "find the biggest file|show the largest one|which takes the most space|select the biggest by size|what uses the most bytes|locate the heaviest file|list the largest file|which has the highest byte count|show the biggest item|find the largest by size|return the largest entry|pick the biggest one",
        "which changed most recently|show the newest file|select the latest edit|find the most recently modified file|what was edited last|locate the last update|return the newest entry|pick the most recent file|show the last file changed|which was modified last|look for the latest version|find the newest one",
        "show videos|find a PDF|delete a photo|rename the song|move the biggest item|show the smallest file|find the oldest file|show photos and music|find the newest image|open a folder|list everything|which is best",
    ),
    (
        "browse still images|look up a photograph|pick a JPEG|display photos only",
        "return a sound recording|locate music tracks|display MP3 files|list audio clips",
        "which has the greatest size|pick the most space consuming item|return the biggest file in bytes|find the maximum file size",
        "pick the latest modification|locate the newest revision|which had the last edit|select the latest file",
        "delete the largest file|show slides|find a movie|list the biggest songs",
    ),
    (
        "where are the vacation shots|pull up my pictures|I need a still photo|can I see my gallery of images|which ones are TIFFs|I'm after a screenshot|show me the camera roll|narrow these down to photographs|just the JPEG files please|bring up the photos from this folder",
        "I want something to listen to|get the sound clips|where are my recorded interviews|just the FLAC tracks please|pull up the podcast episodes|I'm looking for a voice note|which ones are music files|give me audio only|can you retrieve the songs|display the audio recordings in this folder",
        "what is eating up the most storage|which single entry is biggest|pick the one with the most MB|give me the file with maximum bytes|what occupies the most disk space|return the size leader|show me the number one by file size|which is larger than all the rest|what is the largest thing in this directory|give me the biggest of these",
        "give me whatever was edited most recently|which one got updated last|what was touched most recently|show me the most up to date copy|take the file with the latest modification time|pick the freshest version|I need the last edited item|which has the highest modification timestamp|what is the newest thing here|show the file with the most recent change",
        "erase those pictures|change the name of this recording|give me the most recent song|show me all spreadsheets|bring up the tiniest one|sort by creation date|combine these into an archive|which document is the oldest|display photos or audio clips|make a copy of the newest item",
    ),
)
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
