#!/bin/sh
set -eu
a=48
b=36
steps=0
for ((guard = 1; guard <= 20; guard++)); do
    if [ "$a" -gt "$b" ]; then
        a=$((a - b))
        steps=$((steps + 1))
    elif [ "$b" -gt "$a" ]; then
        b=$((b - a))
        steps=$((steps + 1))
    fi
done
echo "$a"
echo "$steps"
