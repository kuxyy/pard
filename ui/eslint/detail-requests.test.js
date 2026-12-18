import { describe, it } from "node:test";
import { RuleTester } from "eslint";
import tseslint from "typescript-eslint";
import { detailRequests } from "./detail-requests.js";

RuleTester.describe = describe;
RuleTester.it = it;
RuleTester.itOnly = it.only;

const tester = new RuleTester({ languageOptions: { parser: tseslint.parser } });

const errors = [{ message: /Ask for a detail only through requestDetail\(\)/ }];

tester.run("detail-requests", detailRequests, {
  valid: [
    "requestDetail({ kind: 'pr', prId, force: false });",
    "commands.prDetail(id);",
    "commands.actionsRunDetail(repo, id, 1, null);",
    "const requestPrDetailAll = 1;",
  ],
  invalid: [
    { code: "commands.requestPrDetailAll(id, false);", errors },
    { code: "commands.requestPrDetail(id, 'Reviews');", errors },
    { code: "commands.actionsRequestRunDetail(repo, id, 1).catch(f);", errors },
  ],
});
