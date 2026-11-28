import { expect, open, test } from "nsh/test";

test("Phase 0 showcase switches themes and toggles planned tasks", async () => {
  const app = await open(".", { width: 1200, height: 800, platform: "windows" });
  await app.waitFor("text:Theme: Paper");
  await app.press("label:Theme Forge");
  await app.waitFor("text:Theme: Forge");
  await app.press("label:Toggle Verify zero-knowledge BIP-39 & HKDF key vectors");
  await app.waitFor("135m / 210m planned");
  expect(app.texts()).toContain("135m / 210m planned");
});
