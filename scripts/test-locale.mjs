import assert from "node:assert/strict";
import test from "node:test";

import { normalizeLocaleForIntl } from "../src/locale.js";

test("normalizes POSIX locale names for Intl", () => {
  assert.equal(normalizeLocaleForIntl("en_US.UTF-8"), "en-US");
  assert.equal(normalizeLocaleForIntl("pt_BR@latin"), "pt-BR");
});

test("falls back for locale names that WebKit can report on Linux", () => {
  for (const locale of ["C", "C.UTF-8", "POSIX", "POSIX.UTF-8", "", undefined]) {
    assert.equal(normalizeLocaleForIntl(locale), "en");
    assert.doesNotThrow(() => new Intl.DisplayNames([normalizeLocaleForIntl(locale)], { type: "region" }));
  }
});

test("preserves valid browser language tags and rejects malformed input", () => {
  assert.equal(normalizeLocaleForIntl("ja-JP"), "ja-JP");
  assert.equal(normalizeLocaleForIntl("not a locale"), "en");
});
