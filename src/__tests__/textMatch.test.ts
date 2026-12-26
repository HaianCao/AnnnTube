import { expect, it } from "vitest";
import { matcher } from "../textMatch";

it("finds words without accents and in any order", () => {
  expect(matcher("son tung")("Sơn Tùng M-TP")).toBe(true);
  expect(matcher("duong di")("Đi trên đường")).toBe(true);
  expect(matcher("SƠN")("son môi")).toBe(true);
  expect(matcher("son mua")("Sơn Tùng")).toBe(false);
  expect(matcher("  ")("anything")).toBe(true);
});
