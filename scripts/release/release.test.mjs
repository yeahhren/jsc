import test from "node:test";
import assert from "node:assert/strict";
import { parseCommit, lintSubject, parseVersion, bumpLevel, bump, groupNotes } from "./release.mjs";

const c = (s, body) => parseCommit("a".repeat(40), s, body);

test("parses conventional headers", () => {
  const x = c("feat(bundler): add thing");
  assert.deepEqual([x.type, x.scope, x.breaking, x.text], ["feat", "bundler", false, "add thing"]);
  assert.equal(c("fix!: drop old api").breaking, true);
  assert.equal(c("fix: x", "BREAKING CHANGE: y").breaking, true);
  assert.equal(c("random subject").type, null);
});

test("lints subjects", () => {
  assert.equal(lintSubject("feat(x): ok"), null);
  assert.equal(lintSubject("Merge branch 'x'"), null);
  assert.match(lintSubject("Fixed stuff"), /does not match/);
  assert.match(lintSubject("wip: stuff"), /unknown type/);
});

test("bump levels follow conventional commits for 0.x and 1.x", () => {
  assert.equal(bumpLevel([c("fix: a")], 0), "patch");
  assert.equal(bumpLevel([c("fix: a"), c("feat: b")], 0), "minor");
  assert.equal(bumpLevel([c("feat!: b")], 0), "minor");
  assert.equal(bumpLevel([c("feat!: b")], 1), "major");
  assert.equal(bump({ major: 1, minor: 2, patch: 3 }, "major"), "2.0.0");
  assert.equal(bump({ major: 1, minor: 2, patch: 3 }, "minor"), "1.3.0");
  assert.equal(bump({ major: 1, minor: 2, patch: 3 }, "patch"), "1.2.4");
});

test("parses versions", () => {
  assert.deepEqual(parseVersion("v1.2.3-pre.4.gabc"), { major: 1, minor: 2, patch: 3, pre: "pre.4.gabc" });
  assert.equal(parseVersion("nightly"), null);
});

test("groups notes and hides release commits", () => {
  const notes = groupNotes(
    [c("feat(cli): upgrade command"), c("fix: crash"), c("chore(release): v1.0.0"), c("feat!: new abi"), c("whatever")],
    { repo: "o/r", from: "v0.1.0", to: "v0.2.0", version: "0.2.0", date: "2026-01-01" },
  );
  assert.match(notes, /^## 0\.2\.0 \(2026-01-01\)/);
  assert.match(notes, /### Breaking Changes\n\n- new abi/);
  assert.match(notes, /### Features\n\n- \*\*cli:\*\* upgrade command/);
  assert.match(notes, /### Bug Fixes\n\n- crash/);
  assert.match(notes, /### Other\n\n- whatever/);
  assert.doesNotMatch(notes, /chore\(release\)|v1\.0\.0\)/);
  assert.match(notes, /compare\/v0\.1\.0\.\.\.v0\.2\.0/);
});
