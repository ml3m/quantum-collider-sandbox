"""Rebuild the 4D reference: uv run --no-project --with xsuite==0.70.0 examples/optics/xsuite_reference.py"""
import json
import math
from pathlib import Path

import xtrack as xt

assert xt.__version__ == '0.120.0'
line = xt.Line(elements=[
    xt.Drift(length=1), xt.Quadrupole(length=.5, k1=1),
    xt.Bend(length=2, angle=.1, k0='from_h', model='bend-kick-bend'),
    xt.Quadrupole(length=.5, k1=-1), xt.Drift(length=1),
])
line.particle_ref = xt.Particles(p0c=100e9, mass0=xt.PROTON_MASS_EV)
initial = dict(method='4d', betx=4, bety=4, alfx=0, alfy=0)
orbit = line.twiss(**initial, x=1e-6, y=-1e-6)
tw = line.twiss(**initial)
rows = [[s, x, y, math.sqrt(bx*1e-8 + (dx*.001)**2),
         math.sqrt(by*1e-8 + (dy*.001)**2), dx]
        for s, x, y, bx, by, dx, dy in zip(tw.s, orbit.x, orbit.y,
                                            tw.betx, tw.bety, tw.dx, tw.dy)]
Path(__file__).with_suffix('.json').write_text(json.dumps(rows, indent=2) + '\n')
