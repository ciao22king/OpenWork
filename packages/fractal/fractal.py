#!/usr/bin/env python3
"""Fractal Sketch: render the Mandelbrot set as ASCII art."""
import argparse

RAMP = " .,:;+*?#@"


def render(width: int, height: int, max_iter: int, zoom: float, cx: float, cy: float, shade: bool) -> None:
    aspect = 2.1
    for row in range(height):
        line = []
        for col in range(width):
            x0 = (col / width - 0.5) * aspect * zoom + cx
            y0 = (row / height - 0.5) * 2 * zoom + cy
            x, y = 0.0, 0.0
            iteration = 0
            while x * x + y * y <= 4.0 and iteration < max_iter:
                x, y = x * x - y * y + x0, 2 * x * y + y0
                iteration += 1
            if iteration >= max_iter:
                line.append(" ")
            else:
                index = min(len(RAMP) - 1, 1 + (iteration * (len(RAMP) - 1)) // max_iter)
                line.append(RAMP[index])
        text = "".join(line)
        if shade:
            print("\u001b[38;5;209m" + text + "\u001b[0m")
        else:
            print(text)


def main() -> int:
    parser = argparse.ArgumentParser(description="Render the Mandelbrot set as ASCII art.")
    parser.add_argument("--width", type=int, default=78, help="characters across")
    parser.add_argument("--height", type=int, default=28, help="lines down")
    parser.add_argument("--iter", type=int, default=60, help="maximum iterations")
    parser.add_argument("--zoom", type=float, default=1.25, help="smaller is closer")
    parser.add_argument("--cx", type=float, default=-0.65, help="center x")
    parser.add_argument("--cy", type=float, default=0.0, help="center y")
    parser.add_argument("--shade", action="store_true", help="use warm ANSI color")
    args = parser.parse_args()
    width = max(20, min(160, args.width))
    height = max(10, min(80, args.height))
    print(f"Fractal Sketch  {width}x{height}  iter={args.iter}  zoom={args.zoom}  center=({args.cx}, {args.cy})")
    render(width, height, max(10, args.iter), max(0.05, args.zoom), args.cx, args.cy, args.shade)
    print("Try: ./run.sh --zoom 0.4 --cx -0.743 --cy 0.131 --shade")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
