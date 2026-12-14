# /// script
# requires-python = "==3.12.*"
# dependencies = ["pythia8mc==8.318.3", "pyhepmc==2.16.1", "numpy==2.5.5"]
# ///
"""Generate e+e- -> gamma*/Z -> mu+mu- and an independent native spectrum."""

from bisect import bisect_right
from hashlib import sha256
from importlib.metadata import version
import json
from pathlib import Path
import sys

import pyhepmc as hepmc
import pythia8mc as pythia


SETTINGS = [
    "Print:quiet = on",
    "Beams:idA = 11",
    "Beams:idB = -11",
    "Beams:eCM = 91.1876",
    "PDF:lepton = off",
    "WeakSingleBoson:ffbar2gmZ = on",
    "23:onMode = off",
    "23:onIfMatch = 13 -13",
    "Random:setSeed = on",
    "Random:seed = 314159",
]
ATTEMPTS = 1000
LOWER_GEV = [0, 10, 20, 30, 40, 50, 60, 80, 120]


def bin_stats():
    return dict(entries=0, sumw=0.0, sumw2=0.0)


def fill(stats, weight):
    stats["entries"] += 1
    stats["sumw"] += weight
    stats["sumw2"] += weight**2


def generate(directory):
    generator = pythia.Pythia("", False)
    for setting in SETTINGS:
        if not generator.readString(setting):
            raise ValueError(setting)
    if not generator.init():
        raise RuntimeError("PYTHIA initialization failed")
    run = hepmc.GenRunInfo()
    run.tools = [("PYTHIA", version("pythia8mc"), "e+e- to mu+mu-")]
    run.attributes["frame"] = "ee_cm"
    run.weight_names = ["nominal"]
    converter = pythia.Pythia8ToFilteredHepMC3(hepmc)
    events = bin_stats()
    multiplicity = {}
    pt = [bin_stats() for _ in range(len(LOWER_GEV) + 1)]
    directory.mkdir(parents=True, exist_ok=False)
    path = directory / "events.hepmc"
    with hepmc.open(path, "w", format="hepmc3") as writer:
        for number in range(ATTEMPTS):
            if not generator.next():
                continue
            info = generator.infoPython()
            weight = info.weightValueByIndex(0)
            fill(events, weight)
            count = 0
            for i in range(generator.event.size()):
                particle = generator.event[i]
                if particle.isFinal():
                    count += 1
                    if particle.idAbs() == 13:
                        fill(pt[min(bisect_right(LOWER_GEV, particle.pT()) - 1, len(LOWER_GEV))], weight)
            fill(multiplicity.setdefault(count, bin_stats()), weight)
            event = hepmc.GenEvent(run)
            if not converter.fill_next_event(evt=event, ievnum=number, pythia=generator):
                raise RuntimeError(f"HepMC3 conversion failed for event {number}")
            writer.write(event)
    if not events["entries"]:
        raise RuntimeError("no events generated")
    with hepmc.open(path) as reader:
        if sum(1 for _ in reader) != events["entries"]:
            raise RuntimeError("incomplete HepMC3 output")
    reference = dict(events=events, multiplicity=multiplicity, muon_pt_lower_gev=LOWER_GEV,
                     muon_pt=pt, muon_pt_overflow=True,
                     cross_section_pb=[info.sigmaGen() * 1e9, info.sigmaErr() * 1e9])
    manifest = dict(attempts=ATTEMPTS, failures=ATTEMPTS - events["entries"], settings=SETTINGS,
                    versions={p: version(p) for p in ("pythia8mc", "pyhepmc", "numpy")},
                    sha256=sha256(path.read_bytes()).hexdigest())
    for name, data in [("reference", reference), ("manifest", manifest)]:
        (directory / f"{name}.json").write_text(json.dumps(data, indent=2, allow_nan=False) + "\n")


if __name__ == "__main__":
    generate(Path(sys.argv[1]))
