#!/bin/sh
set -eu
add() {
    local a=$1
    local b=$2
    echo $((a + b))
}
total=0
for ((i = 1; i <= 5; i++)); do
    total=$((total + i))
done
step=10
for ((k = 1; k <= 3; k++)); do
    total=$((total + step))
    step=$((step + 10))
done
i=0
for ((j = 1; j <= 3; j++)); do
    i=$((i + 1))
done
if [ "$total" -gt 10 ]; then
    echo big
    echo "$total"
else
    echo small
fi
add "$total" "$i"
