import { describe, expect, it } from "vitest";

import { initialCtrlAsCmd } from "./keyboard";

describe("initialCtrlAsCmd", () => {
  it("remaps Control for a Linux or Windows viewer by default", () => {
    expect(initialCtrlAsCmd(null, false)).toBe(true);
  });

  it("leaves Control alone for a macOS viewer by default", () => {
    expect(initialCtrlAsCmd(null, true)).toBe(false);
  });

  it("honours a stored choice", () => {
    expect(initialCtrlAsCmd("false", false)).toBe(false);
    expect(initialCtrlAsCmd("true", true)).toBe(true);
  });
});
