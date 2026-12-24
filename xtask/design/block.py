"""Writes the check block as `block.step` and `block.stl` into the directory
given as the argument. The block only tries the export of models: it is not a
part of the device.

With `--random-size` its height varies from run to run, which makes the
comparison of two exports fail."""

import argparse
import random
from pathlib import Path

from build123d import Box, Cylinder, export_step, export_stl

# The date in the header of the STEP file, which would otherwise be the time of
# the export.
TIMESTAMP = "2026-01-01T00:00:00"

parser = argparse.ArgumentParser()
parser.add_argument("directory", type=Path)
parser.add_argument("--random-size", action="store_true")
arguments = parser.parse_args()
arguments.directory.mkdir(parents=True, exist_ok=True)

# In millimeters.
height = 10.0
if arguments.random_size:
    height += random.uniform(0.1, 1.0)

block = Box(30, 20, height) - Cylinder(4, height)
block.label = "check block"
if not export_step(block, arguments.directory / "block.step", timestamp=TIMESTAMP):
    raise SystemExit("cannot write block.step")
if not export_stl(block, arguments.directory / "block.stl"):
    raise SystemExit("cannot write block.stl")
