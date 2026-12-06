# PARITY MATRIX

Authoritative feature-parity tracking (SPEC §33). Status legend:

- ✅ done + verified against upstream
- 🟡 in progress / partial
- ⬜ not started

Verification columns: **Behavioral** = differential/property tested vs upstream;
**Visual** = screenshot-compared vs upstream.

| Feature | Upstream source | Rust location | Status | Behavioral | Visual | Tests / notes |
|---|---|---|---|---|---|---|
| Colors (8) + RGB mixing | `game/colors.js` | `sim/color.rs` | ✅ | ✅ | n/a | unit `mixing_is_or`; covered by shape oracle |
| Sub-shapes (R/C/S/W) | `game/shape_definition.js` | `sim/shape.rs` | ✅ | ✅ | ⬜ | — |
| Shape short-key parse/serialize | `shape_definition.js fromShortKey/getHash` | `sim/shape.rs` | ✅ | ✅ | n/a | oracle `hash`/`valid` (8011 cases) |
| Shape validity check | `isValidShortKey` | `sim/shape.rs::is_valid_short_key` | ✅ | ✅ | n/a | oracle `valid` incl. invalid keys |
| Shape rotate CW/CCW/180 | `cloneRotate*` | `sim/shape.rs::clone_rotate_*` | ✅ | ✅ | ⬜ | oracle (12000 cases) |
| Shape cut (quadrant filter) | `cloneFilteredByQuadrants` | `sim/shape.rs::clone_filtered_by_quadrants` | ✅ | ✅ | ⬜ | oracle (12000 cases) |
| Shape paint (1 & 4 color) | `cloneAndPaintWith*` | `sim/shape.rs::clone_and_paint_with*` | ✅ | ✅ | ⬜ | oracle (8000 cases) |
| Shape stack | `cloneAndStackWith` | `sim/shape.rs::clone_and_stack_with` | ✅ | ✅ | ⬜ | oracle (3000 cases) |
| Items (shape/color/boolean) + resolver | `game/items/*`, `base_item.js`, `item_resolver.js` | `sim/item.rs` | ✅ | ✅ | ⬜ | unit tests; exercised by belt oracle (6 item kinds) |
| RNG (Alea PRNG) | `core/rng.ts` | `sim/rng.rs` | ✅ | ✅ | n/a | bit-exact: 20000 draws, 10 seeds (`differential_rng`) |
| World generation (lower/resource layer) | `game/map_chunk.js` | `sim/worldgen.rs` | ✅ | ✅ | ⬜ | 430 chunks / 110k tiles, 5 seeds (`differential_worldgen`); color+shape patches, predefined chunks |
| World map (seed, chunk storage, entity layer) | `game/map.js`, `map_chunk.js` | `sim/map.rs` | ✅ | ✅ | n/a | 601 chunks' contents + 640 lower-layer probes vs upstream (`differential_world`); render-only aggregates omitted |
| Chunk/entity storage | `game/map.js`, `entity*.js` | `sim/map.rs`, `sim/entity.rs` | ✅ | ✅ | n/a | uids, contained lists and order compared per op |
| Building placement | `game/static_map_entity.js`, `meta_building*.js`, `logic.js` | `sim/building.rs`, `sim/world.rs` | 🟡 | ✅ | ⬜ | belt, storage, miner (+chainable), tunnels (2 tiers), cutter/rotator/stacker/mixer/painter variants, balancer, trash, hub; auto-orientation, replace, delete verified (2,005 places / 536 removes); WiredPins slots ported (storage writes its pins; saved); wire networks and prePlacementCheck not ported |
| Conveyor belts | `game/belt_path.js`, `systems/belt.js` | `sim/belt.rs` | 🟡 | ✅ | ⬜ | reference impl, 5,318 ops / 32,399 ticks exact vs upstream; hands over to processors, tunnels and storage; filter pass-over not ported; not yet optimized |
| Underground belts | `systems/underground_belt.js` | `sim/underground.rs` | ✅ | ✅ | ⬜ | both tiers, linking, travel time, backpressure (10/16 pending), smart placement; machine fixture |
| Miners | `systems/miner.js` | `sim/miner.rs` | ✅ | ✅ | ⬜ | timing, chained miners + overflow buffer; machine fixture |
| Cutter/Rotator/Stacker/Painter/Mixer | `systems/item_processor.js`, `buildings/*` | `sim/item_processor.rs` | 🟡 | ✅ | ⬜ | all variants, charges, bonus time; quad painter verified only with no wires connected (wire networks not ported) |
| Balancer (splitter/merger) | `buildings/balancer.js`, `item_processor.js` | `sim/building.rs`, `sim/item_processor.rs` | ✅ | ✅ | ⬜ | all 5 variants, every rotation; hub fixture |
| Storage / Trash | `systems/storage.js`, `buildings/trash.js` | `sim/entity.rs`, `sim/item_processor.rs` | ✅ | ✅ | ⬜ | storage (machine fixture); trash from all four sides (hub fixture) |
| Hub + goals + progression | `game/hub_goals.js`, `modes/regular.js`, `systems/hub.js` | `sim/hub_goals.rs`, `sim/levels.rs` | ✅ | ✅ | ⬜ | story played into freeplay; upgrades bought; level table, 292 upgrade tiers, 1,970 freeplay goals vs upstream |
| Blueprints | `game/blueprint.ts` | — | ⬜ | ⬜ | ⬜ | — |
| Wires + logic gates | `systems/wire.js`, `logic_gate.js`, etc. | — | ⬜ | ⬜ | ⬜ | — |
| Displays / Readers / Filters | `systems/{display,belt_reader,filter}.js` | — | ⬜ | ⬜ | ⬜ | — |
| Tick loop + system order | `core.js`, `time.js`, `dynamic_tickrate.js`, `game_system_manager.js` | `sim/time.rs`, `sim/world.rs` | ✅ | ✅ | n/a | real upstream loop in the oracle; ticks per frame at 10–240 Hz; HUD pause path not ported |
| Item ejector | `systems/item_ejector.js` | `sim/ejector.rs` | ✅ | ✅ | n/a | caches, stale areas, progress, pass-over to belts/processors/tunnels/storage |
| Statistics / production analytics | `game/production_analytics.js` | `sim/analytics.rs` | ✅ | ✅ | ⬜ | every slice of produced/stored/delivered compared per op (hub fixture) |
| Save load/save (v1010) | `savegame/*`, `core/read_write_proxy.js` | `sim/save/*`, `save/*` | ✅ | ✅ | n/a | dump + msgpack exact vs upstream's serializer (233 saves, 165 loads, `saves_match_upstream`, msgpack interop); strict loader (`save_loader`); gzip files and `savegames.bin` vs CE-style files and the web compression APIs (`shapez-save` tests); older save versions refused like CE |
| Puzzle DLC | `game/modes/*`, `savegame/puzzle_serializer.js` | — | ⬜ | ⬜ | ⬜ | Phase 5 |
| Rendering (wgpu/WESL) | `core/*`, `game/core.js`, `game/systems/*` draw | `render/*` | 🟡 | n/a | 🟡 | world, buildings, items, overview drawn; pixel-compared with `tools/parity` (fresh game 1.37% of pixels differ, demo factory 2.70%; was 67%); text uses Chromium's gamma tables and Skia's fake bold; text edges still differ; `backdrop-filter: blur()` is a Gaussian pass in `render/gpu.rs` (`shaders/backdrop.wesl`); balancer underlays, acceptor animations, wires not drawn; rounded rects approximated with segments |
| Camera + input | `game/camera.js`, `core/input_distributor.js`, `key_action_mapper.js` | `app/controls.rs`, `app/input.rs`, `app/main.rs` | 🟡 | 🟡 | n/a | default bindings, drag inertia, wheel to cursor, WASD, edge pan, zoom/center animation; unit tests + `play.rs`; touch and keybinding settings not ported |
| Building placement UI | `hud/parts/building_placer*.js` | `app/placer.rs` | 🟡 | 🟡 | 🟡 | place, drag, rotate, variants, pipette, direction lock, delete, preview; `play.rs`; blueprints and the variants panel not ported |
| Mass selection | `hud/parts/mass_selector.js` | `app/mass_select.rs`, `sim/world.rs` (`clear_building_contents`) | 🟡 | ✅ | ✅ | Ctrl-drag, Shift adds, Escape clears, Delete, B clears items (machine fixture `mass_select_clear`); replayed against upstream (`tools/parity/input/mass_select*.txt`) and its drawing pixel-compared; C and X wait for blueprints; the >100 confirm and "blueprints not unlocked" dialogs work (`mass_delete_dialog.txt`) |
| HUD: toolbar, game menu, pinned shapes | `hud/parts/{buildings_toolbar,base_toolbar,game_menu,pinned_shapes}.js` | `app/hud.rs` | 🟡 | 🟡 | 🟡 | layout from upstream SCSS; Tab cycling; wires buildings always locked; the settings button opens the pause menu, stats opens statistics; the info buttons and entrance/slide animations missing |
| HUD: interactive tutorial | `hud/parts/interactive_tutorial.js` | `app/hud.rs`, `sim/tutorial.rs` | 🟡 | 🟡 | 🟡 | panel, rich text, animated GIF, toolbar glow and arrow pixel-compared; the 1_1/1_2 canvas overlays (shown while a building is selected) and the tutorial sound missing |
| HUD: waypoints | `hud/parts/waypoints.js` | `app/hud.rs` | 🟡 | 🟡 | 🟡 | list, HUB compass, sorting, click to move pixel-compared; creating, renaming and deleting markers and map-overview markers missing |
| HUD: vignette, keybinding overlay | `hud/parts/{vignette_overlay,keybinding_overlay}.js` | `app/hud.rs` | 🟡 | 🟡 | ✅ | pixel-compared; unit `keybinding_hints_follow_upstreams_conditions` |
| HUD: shop, level complete, notifications | `hud/parts/{shop,unlock_notification,notifications}.js` | `app/hud.rs` | 🟡 | 🟡 | 🟡 | buy, pin/unpin, reward text and pictures, 1.5 s button lock, notification timing, the HUD left drawn and blurred under the shop (`shop_look.txt`, 1.3/255 mean difference); the shape viewer ("i") button, dialog background pattern, rounded image corners, `<strong>` highlighting and the level 3/5 dialogs missing |
| Game loop + autosave | `states/ingame.js`, `game/core.js`, `game/automatic_save.js` | `app/game.rs` | 🟡 | 🟡 | n/a | 120 s autosave, save button, open newest save; saves on window close (upstream saves on leaving the game); pause path not ported |
| HUD: statistics | `hud/parts/statistics*.js`, `css/ingame_hud/statistics.scss` | `app/statistics.rs`, `sim/analytics.rs` | ✅ | ✅ | ✅ | G or the menu button opens it; sources, units, sorted, detailed/icons, pinned first, graphs, scrollbar, wheel, 1 s rerender; replayed (`stats.txt`) and compared by eye with upstream's screenshots |
| Main menu, savegame list | `states/main_menu.js`, `css/states/main_menu.scss`, `core/state_manager.js` | `app/main_menu.rs`, `app/shell.rs`, `render/bg_video.rs` | 🟡 | ✅ | 🟡 | the window opens on it (`--continue` skips it); background video (frames built in), logo, social links, play/continue, new game, resume, delete with its warning, the puzzle box's recommendation, links, Escape exits; 0.2 s state fades; side by side with upstream's at 1280x720 (`menu_shot`), boxes within a pixel; import, download, rename, the language chooser, the mods and changelog screens and the puzzle mode not yet |
| Settings | `states/settings.js` | — | ⬜ | ⬜ | ⬜ | the menu's and the pause menu's settings buttons do nothing yet |
| HUD: modal dialogs | `hud/parts/modal_dialogs.js`, `core/modal_dialog_elements.ts`, `css/ingame_hud/dialogs.scss` | `app/dialogs.rs` | 🟡 | ✅ | ✅ | info and warning dialogs, stacking, Enter/Escape buttons with keycaps, timed buttons, fade-in; replayed (`mass_delete_dialog.txt`) and pixel-compared (box 5/255 mean difference, from text edges; whole frame 0.8/255 with the backdrop blur); input dialogs, close buttons and the loading dialog not ported |
| HUD: pause menu | `hud/parts/settings_menu.js`, `css/ingame_hud/settings_menu.scss` | `app/settings_menu.rs` | 🟡 | ✅ | ✅ | Escape after the placers, the gear button, continue, pauses the game and the canvas; replayed (`pause_menu.txt`, 0.6/255 mean difference); back to the menu saves and returns to it; its settings button waits for that screen |
| UI (states) | `src/js/states/*`, `src/css/*` | `app/hud.rs` | 🟡 | ⬜ | ⬜ | in-game HUD only |
| Audio | `platform/sound.js`, `sound_proxy.js` | — | ⬜ | ⬜ | ⬜ | — |
| Localization | `translations/`, `languages.ts` | — | ⬜ | ⬜ | ⬜ | preserve resources |
