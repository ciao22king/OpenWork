#!/usr/bin/env python3
"""Maze Runner: carve a perfect maze and solve it with breadth-first search."""
import argparse
import random
from collections import deque


def carve(width: int, height: int, rng: random.Random):
    grid = [["#"] * (width * 2 + 1) for _ in range(height * 2 + 1)]
    start = (0, 0)
    grid[1][1] = " "
    stack = [start]
    seen = {start}
    while stack:
        x, y = stack[-1]
        moves = []
        for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            nx, ny = x + dx, y + dy
            if 0 <= nx < width and 0 <= ny < height and (nx, ny) not in seen:
                moves.append((nx, ny, dx, dy))
        if not moves:
            stack.pop()
            continue
        nx, ny, dx, dy = rng.choice(moves)
        grid[y * 2 + 1 + dy][x * 2 + 1 + dx] = " "
        grid[ny * 2 + 1][nx * 2 + 1] = " "
        seen.add((nx, ny))
        stack.append((nx, ny))
    return grid


def solve(grid, width: int, height: int):
    start = (1, 1)
    goal = (height * 2 - 1, width * 2 - 1)
    queue = deque([start])
    parent = {start: None}
    while queue:
        cell = queue.popleft()
        if cell == goal:
            break
        y, x = cell
        for dy, dx in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            ny, nx = y + dy, x + dx
            if 0 <= ny <= height * 2 and 0 <= nx <= width * 2 and grid[ny][nx] == " ":
                if (ny, nx) not in parent:
                    parent[(ny, nx)] = cell
                    queue.append((ny, nx))
    path = []
    cell = goal
    while cell is not None and cell in parent:
        path.append(cell)
        cell = parent[cell]
    return path


def main() -> int:
    parser = argparse.ArgumentParser(description="Generate and solve an OpenWork maze.")
    parser.add_argument("--width", type=int, default=11, help="cells across (2-30)")
    parser.add_argument("--height", type=int, default=8, help="cells down (2-20)")
    parser.add_argument("--seed", type=int, default=None, help="random seed")
    parser.add_argument("--solve", action="store_true", help="draw the shortest path with dots")
    args = parser.parse_args()
    width = max(2, min(30, args.width))
    height = max(2, min(20, args.height))
    rng = random.Random(args.seed) if args.seed is not None else random.Random()
    grid = carve(width, height, rng)
    if args.solve:
        for y, x in solve(grid, width, height):
            if (y, x) not in ((1, 1), (height * 2 - 1, width * 2 - 1)):
                grid[y][x] = "."
        grid[1][1] = "S"
        grid[height * 2 - 1][width * 2 - 1] = "E"
    print(f"Maze Runner {width}x{height}  seed={args.seed if args.seed is not None else 'random'}")
    print("+" + "-" * (width * 2 + 1) + "+")
    for row in grid:
        print("|" + "".join(row) + "|")
    print("+" + "-" * (width * 2 + 1) + "+")
    if args.solve:
        print("S = start, E = exit, . = shortest path")
    else:
        print("Add --solve to draw the shortest path.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
