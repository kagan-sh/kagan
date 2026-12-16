#!/usr/bin/env python3
"""Print the #rrggbb color at x,y in a PNG, using browser-pixels.py's decoder."""
import importlib.util
import sys
from pathlib import Path

path, x, y = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
sys.argv = [sys.argv[0], "", "000000"]
spec = importlib.util.spec_from_file_location(
    "browser_pixels", Path(__file__).resolve().parents[1] / "browser-pixels.py"
)
browser_pixels = importlib.util.module_from_spec(spec)
spec.loader.exec_module(browser_pixels)
channels, row = browser_pixels.rows(path)[y]
at = x * channels
print(f"{row[at]:02x}{row[at + 1]:02x}{row[at + 2]:02x}")
