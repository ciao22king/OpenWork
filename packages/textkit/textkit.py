"""TextKit: small, dependency-free text helpers for Python projects."""
import re
from collections import Counter

WORDS_PER_MINUTE = 200


def words(text: str) -> list:
    return re.findall(r"[A-Za-z0-9']+", text.lower())


def word_count(text: str) -> int:
    return len(words(text))


def top_words(text: str, limit: int = 5) -> list:
    return Counter(words(text)).most_common(limit)


def slugify(text: str) -> str:
    slug = re.sub(r"[^a-z0-9]+", "-", text.lower()).strip("-")
    return slug or "untitled"


def reading_time(text: str) -> int:
    count = word_count(text)
    return max(1, round(count / WORDS_PER_MINUTE)) if count else 0


def summarize(text: str, sentence_limit: int = 2) -> str:
    sentences = [part.strip() for part in re.split(r"(?<=[.!?])\s+", text.strip()) if part.strip()]
    return " ".join(sentences[:sentence_limit])


def stats(text: str) -> dict:
    return {
        "characters": len(text),
        "words": word_count(text),
        "unique_words": len(set(words(text))),
        "sentences": len([part for part in re.split(r"[.!?]+", text) if part.strip()]),
        "reading_minutes": reading_time(text),
        "slug": slugify(text[:40]),
    }
