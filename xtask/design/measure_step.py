"""Prints what STEP files describe, as a JSON list with one object per file:
the number of solids, their volume in cubic millimeters and the corners of the
bounding box in millimeters. The files are the arguments."""

import json
import sys

from build123d import import_step


def measure(path):
    shape = import_step(path)
    solids = shape.solids()
    box = shape.bounding_box()
    return {
        "solids": len(solids),
        "volume": sum(solid.volume for solid in solids),
        "min": [box.min.X, box.min.Y, box.min.Z],
        "max": [box.max.X, box.max.Y, box.max.Z],
    }


print(json.dumps([measure(path) for path in sys.argv[1:]]))
