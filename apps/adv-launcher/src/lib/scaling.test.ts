import assert from "node:assert/strict";
import test from "node:test";
import { normalizeGameScale, normalizeGlobalScale } from "./scaling.ts";

test("global scaling defaults to Fit and keeps an explicit integer preference", () => {
  for (const value of [undefined, "auto", "fill", "fit"]) {
    assert.equal(normalizeGlobalScale(value), "fit");
  }
  assert.equal(normalizeGlobalScale("int"), "int");
});

test("legacy game overrides select Fit instead of inheriting the global scale", () => {
  for (const value of ["auto", "fill"]) {
    assert.equal(normalizeGameScale(value) ?? "int", "fit");
  }
  assert.equal(normalizeGameScale(undefined) ?? "int", "int");
  for (const value of ["fit", "int", "stretch", "custom"]) {
    assert.equal(normalizeGameScale(value), value);
  }
});
