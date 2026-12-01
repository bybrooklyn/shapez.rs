// Registers the oracle's stub loader (see loader.mjs) for use via
//   node --import ./tools/oracle/register.mjs <script>
import { register } from "node:module";
register("./loader.mjs", import.meta.url);
