// Registers the world oracle loader (see world_loader.mjs) for use via
//   node --import ./tools/oracle/world_register.mjs <script>
import { register } from "node:module";
import { dirname, resolve as pathResolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const upstreamRoot =
    process.env.SHAPEZ_UPSTREAM ?? pathResolve(here, "..", "..", "upstream/shapez-community-edition");
const gameDirUrl = pathToFileURL(pathResolve(upstreamRoot, "src/js/game")).href;
register("./world_loader.mjs", import.meta.url, { data: { gameDirUrl } });
