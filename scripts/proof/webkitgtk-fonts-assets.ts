// Prints, as JSON, what scripts/proof/webkitgtk-fonts.py puts into a real WebKitGTK page: the e2e
// Tauri IPC mock as a script for document start, and the font probe of ui/e2e/font-probe.ts. Run by
// the Python proof (node strips the types); not part of the suite.
import { mockIpc } from "../../ui/e2e/tauri-mock.ts";
import { probe, PROBE_ARGS } from "../../ui/e2e/font-probe.ts";
import { SIGNED_IN } from "../../ui/e2e/fonts-fixture.ts";

let init = "";
// `mockIpc` only needs a page to route requests and to hand its init script to.
const page = {
  context: () => ({ route: async () => {} }),
  addInitScript: async (script: (arg: unknown) => void, arg: unknown) => {
    init += `(${script.toString()})(${JSON.stringify(arg)});\n`;
  },
};
await mockIpc(page as never, SIGNED_IN);
console.log(JSON.stringify({ init, probe: `(${probe.toString()})`, args: PROBE_ARGS }));
