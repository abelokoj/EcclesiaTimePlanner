import { expect, open, test } from "nsh/test";

test("Ecclesia Time Planner v3 navigates workspaces, toggles tasks, switches themes and icons", async () => {
  const app = await open(".", { width: 1280, height: 960, platform: "windows" });

  // Default Today workspace
  await app.waitFor("Schedule");
  await app.waitFor("Focus timer");
  await app.waitFor("1/5");
  await app.press("label:Complete Organize research notes");
  await app.waitFor("2/5");

  // Focus Studio
  await app.press("label:Focus");
  await app.waitFor("Short break");
  await app.waitFor("25:00");
  await app.press("label:Short break");
  await app.waitFor("05:00");

  // World Clock & Reminders
  await app.press("label:World clock");
  await app.waitFor("Day and night");
  await app.press("label:Reminders");
  await app.waitFor("Next up");

  // Settings: themes, tickmarks, and default World Clock (Numbered) icon
  await app.press("label:Settings");
  await app.waitFor("Appearance");
  await app.waitFor("World Clock (Numbered)");
  await app.press("label:Theme Quiet Dark");
  await app.press("label:Theme Paper");
  await app.press("label:Tickmark style Brush");
  await app.press("label:Tickmark style Original");
  await app.press("label:Tickmark size 27px");
  await app.press("label:Tickmark size 25px");
  await app.press("label:Habit box style Theme Fill");
  await app.press("label:Habit box style Clean Outline");
  await app.press("label:App icon Day Planner (Numbered)");
  await app.waitFor("Selected Day Planner (Numbered)");
  await app.press("label:App icon World Clock (Numbered)");
  await app.waitFor("Selected World Clock (Numbered)");
  expect(app.texts()).toContain("Preferences for this workspace");
});
