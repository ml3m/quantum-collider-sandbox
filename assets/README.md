# README images

These images are captures of the application and its generated event display at revision `29791f7`. Simulation seeds use the default value of 42. Image compression and downsampling preserve the captured content.

| Image | Capture |
|---|---|
| `cluster.jpg` | Native 1,500 × 1,000 desktop capture, saved as JPEG |
| `workspace.jpg` | Native 1,120 × 800 desktop capture, saved as JPEG |
| `plasma.png` | Native 1,120 × 800 desktop capture |
| `reconstruction.png` | Generated HTML at a 1,280 × 750 browser viewport with device scale 2, downsampled to 1,600 × 938 |

## Recreate the views

Build with desktop support and choose fresh output filenames. Set the application window dimensions to those listed above before capturing. A tiling window manager may override the requested size.

```sh
cargo build --release --locked
bin=target/release/collider
"$bin" --demo cluster --steps 2600 --clean --screenshot cluster.png
"$bin" --demo cluster --steps 2600 --screenshot workspace.png
"$bin" --particles 100000 --steps 100 --voxels --screenshot plasma.png

"$bin" detector --config examples/detector/curved.json --steps examples/detector/curved.csv --output hits.csv
"$bin" reconstruction --hits hits.csv --bz 2 --truth examples/detector/truth.csv --display event.html --output tracks.json
```

Open `event.html` in a browser and capture the page. The example contains synthetic detector hits with supplied track associations. Particle display radii and trail colors are illustrative. The voxel legend shows occupancy, not a calibrated material density.
