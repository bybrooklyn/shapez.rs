# The drawing race

Times a frame of shapez.rs and of the other Rust port
([Flyns157/Shapez.rust](https://github.com/Flyns157/Shapez.rust), commit
`e142bbf`) on the same computer, factory and views:

```
tools/race/draw.sh
```

It opens each game's own window four times in all, with vsync off, walks
both through nine views and prints one table to paste. The first run builds
the rival (Bevy, 5 to 20 minutes); after that it takes about four minutes.
Leave the mouse alone meanwhile, as a hovered button is more to draw.

It installs nothing and stays in `target/draw-race` (about 5 GB, safe to
delete). Both games run with a home folder in there, so your savegames and
settings are neither read nor written.

| File | |
|---|---|
| `draw.sh` | the one command |
| `factory.py` | writes the factory: 56,160 buildings, lines of storages, cutters, rotators, stackers and trash cans packed tight |
| `meter.rs` | the views and the stopwatch, compiled into both games |
| `rival.patch` | adds the stopwatch to the rival; nothing else of it changes, and it does nothing without `RACE_FACTORY` |
| `table.py` | reads the logs and prints the table |

Ours is `crates/app/examples/draw_race.rs`. `crates/app/examples/view_cost.rs`
times only the processor's share of the same views, with no window.

What the columns mean, in milliseconds a frame (each the best of the runs):

- **whole frame**: the median time from one frame to the next.
- **slowest 1%**: the 99th percentile, what a stutter feels like.
- **processor**: time spent by every thread of the game, the graphics
  driver's included. The game's own ticks are in it.
- **graphics card**: how busy `nvidia-smi` says the card was, times the
  frame. A rough figure. Without a card this column is what drawing in
  software took instead, and the whole frame is mostly that.

The rival looks for the rotators' pictures under the original game's
spelling (`rotater`); the community edition's files say `rotator`, so the
script copies them, or it would draw nothing for them.
