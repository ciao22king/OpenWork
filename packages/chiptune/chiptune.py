#!/usr/bin/env python3
"""Chiptune Forge: build a short 8-bit melody as a mono 16-bit WAV file."""
import argparse
import math
import os
import struct
import wave

RATE = 22050
# (MIDI note, beats) with 0 = rest.
MELODY = [
    (69, 0.5), (72, 0.5), (76, 0.5), (72, 0.5),
    (74, 0.5), (77, 0.5), (81, 1.0),
    (76, 0.5), (74, 0.5), (72, 0.5), (69, 0.5),
    (71, 0.5), (74, 0.5), (69, 1.0),
    (0, 0.5), (69, 0.5), (72, 0.5), (76, 0.5),
    (79, 0.5), (76, 0.5), (74, 0.5), (72, 0.5),
    (71, 0.5), (69, 0.5), (67, 0.5), (69, 1.5),
]


def frequency(note: int) -> float:
    return 440.0 * (2.0 ** ((note - 69) / 12.0))


def note_samples(note: int, beats: float, tempo: int, duty: float):
    seconds = beats * 60.0 / tempo
    total = int(RATE * seconds)
    if note == 0:
        return [0.0] * total
    freq = frequency(note)
    attack = max(1, int(RATE * 0.008))
    release = max(1, int(RATE * 0.06))
    out = []
    phase = 0.0
    for index in range(total):
        phase = (phase + freq / RATE) % 1.0
        sample = 0.7 if phase < duty else -0.7
        # Simple envelope so notes do not click.
        if index < attack:
            sample *= index / attack
        elif index > total - release:
            sample *= max(0.0, (total - index) / release)
        out.append(sample * 0.28)
    return out


def main() -> int:
    parser = argparse.ArgumentParser(description="Render an 8-bit melody to WAV.")
    parser.add_argument("--out", default="chiptune.wav", help="output WAV path")
    parser.add_argument("--tempo", type=int, default=140, help="beats per minute")
    parser.add_argument("--loops", type=int, default=1, help="repeat the melody")
    parser.add_argument("--duty", type=float, default=0.5, help="pulse width (0.1-0.5)")
    args = parser.parse_args()
    duty = max(0.1, min(0.5, args.duty))
    samples = []
    for _ in range(max(1, args.loops)):
        for note, beats in MELODY:
            samples.extend(note_samples(note, beats, args.tempo, duty))
    out_path = os.path.abspath(args.out)
    with wave.open(out_path, "wb") as wav:
        wav.setnchannels(1)
        wav.setsampwidth(2)
        wav.setframerate(RATE)
        frames = bytearray()
        for sample in samples:
            value = int(max(-1.0, min(1.0, sample)) * 32767)
            frames.extend(struct.pack("<h", value))
        wav.writeframes(bytes(frames))
    seconds = len(samples) / RATE
    print("Chiptune Forge")
    print(f"tempo: {args.tempo} bpm   loops: {max(1, args.loops)}   duty: {duty:.2f}")
    print(f"wrote {len(samples)} samples ({seconds:.2f} s, {RATE} Hz mono 16-bit)")
    print(f"file: {out_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
