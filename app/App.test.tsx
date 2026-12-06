import { expect, open, test } from "nsh/test";

test("Ecclesia Time Planner navigates all core workspaces, switches themes, and locks vault", async () => {
  const app = await open(".", { width: 1280, height: 840, platform: "windows" });
  await app.waitFor("Overview");
  await app.press("label:Today");
  await app.waitFor("Today's Slate");
  await app.press("label:Toggle Verify zero-knowledge BIP-39 & HKDF key vectors");
  await app.waitFor("135m / 210m planned");

  await app.press("label:Focus");
  await app.waitFor("text:25:00");

  await app.press("label:Vault & Sync");
  await app.press("label:Color Theme");
  await app.press("label:Theme Quiet Light");
  await app.waitFor("Quiet Light");
  await app.press("label:Color Theme");
  await app.press("label:Theme Quiet Dark");
  await app.waitFor("Quiet Dark");
  await app.press("label:Color Theme");
  await app.press("label:Theme Forge");
  await app.waitFor("Forge");
  await app.press("Lock Vault Now");
  await app.waitFor("Ecclesia Vault Locked");
  await app.press("Unlock Vault");
  expect(app.texts()).toContain("Vault & Sync");
});
