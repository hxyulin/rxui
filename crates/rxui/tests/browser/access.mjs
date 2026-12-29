// What assistive technology gets: cases for `check.mjs`. Like it, they read the accessibility
// tree of Chromium, and act on the invisible elements as a screen reader does.

const ROOT = "rxui-rxui-0";

/** The nodes of the tree without text and unnamed groups. */
async function nodes(t) {
  return (await t.tree()).filter((node) => !node.plain).map((node) => node.text);
}
/** Waits until the tree has these nodes in this order, with others between them. */
async function reads(t, ...expected) {
  const end = Date.now() + 5000;
  for (;;) {
    const all = await nodes(t);
    let next = 0;
    for (const node of all) if (node === expected[next]) next++;
    if (next === expected.length) return;
    if (Date.now() > end) throw new Error(`no ${expected[next]} at its place in:\n${all.join("\n")}`);
    await t.pause(20);
  }
}
async function readsNo(t, start) {
  const end = Date.now() + 5000;
  for (;;) {
    const all = await nodes(t);
    if (!all.some((node) => node.startsWith(start))) return;
    if (Date.now() > end) throw new Error(`still ${start} in:\n${all.join("\n")}`);
    await t.pause(20);
  }
}
/** Waits until `f` gives the expected value in the page. */
async function until(t, what, f, expected, argument) {
  const end = Date.now() + 5000;
  for (;;) {
    const now = JSON.stringify(await t.run(f, argument));
    if (now === JSON.stringify(expected)) return;
    if (Date.now() > end) throw new Error(`${what}: expected ${JSON.stringify(expected)}, got ${now}`);
    await t.pause(20);
  }
}
/** Role and name of what a screen reader reads for the focus: an element of the mirror or the
 * field. */
const focused = (t, what, expected) => until(t, `focus ${what}`, () => {
  const holder = document.activeElement;
  const active = document.getElementById(holder.getAttribute("aria-activedescendant"));
  const target = active ?? holder;
  const labels = target.getAttribute("aria-labelledby")?.split(" ")
    .map((id) => document.getElementById(id)?.textContent).join(" ");
  const role = target.getAttribute("role") ?? target.type ?? target.localName;
  return [role, target.ariaLabel ?? labels ?? target.textContent];
}, expected);
const parts = (t, expected) => until(t, "state of the view", () => page.parts(), expected);
const START = ["0", "0", "0", "first text", "", "one\ntwo", "none"];
const state = (changes) => START.map((value, i) => changes[i] ?? value);
/** Does something to an element of the mirror, as assistive technology does. */
const assist = (t, role, name, action) =>
  t.page.getByRole(role, { name, exact: true }).first().evaluate(action);
/** Counts the changes of the mirror from now on. */
async function watch(t) {
  await t.pause(400);
  await t.run((root) => {
    seen.changes = [];
    new MutationObserver((changes) => {
      for (const { type, target, attributeName } of changes) {
        seen.changes.push(`${type} ${attributeName ?? ""} ${target.id ?? target.textContent}`);
      }
    }).observe(document.getElementById(root),
      { attributes: true, characterData: true, childList: true, subtree: true });
  }, ROOT);
}
const changes = (t) => t.run(() => seen.changes);
const aligned = (t, what) => until(t, what, (root) => {
  const [a, b] = ["rxui", root].map((id) => document.getElementById(id).getBoundingClientRect());
  return ["left", "top", "width", "height"].every((side) => Math.abs(a[side] - b[side]) < 1);
}, true, ROOT);
const up = (e) => {
  e.stepUp();
  for (const name of ["input", "change"]) e.dispatchEvent(new Event(name, { bubbles: true }));
  return e.value;
};

const PARTS = { view: "parts", query: "&size=600x640", only: "cpu", viewport: [700, 760], together: true };
const CONTROLS = { view: "controls", query: "&size=900x780", only: "cpu", viewport: [1000, 860], together: true };
const DATA = { view: "data", query: "&size=900x780", only: "cpu", viewport: [1000, 860], together: true };

export const cases = (equal) => [
  ["accessibility: roles, names and states", async (t) => {
    await reads(t, 'group "Demo"', 'heading "Settings" level:1', 'link "manual"',
      'button "Save" (Writes the file)', 'textbox "Name" = first text', 'textbox "Secret"',
      'textbox "Notes" = one\ntwo multiline:true', 'slider "Volume" = 0 valuemin:0 valuemax:10',
      'button "Old"', 'group "Days"', 'button "Monday"', 'button "Tuesday"', 'listbox "Items"',
      'option "Row 0"', 'option "Row 1"');
    // A sentence keeps its order around the link.
    const texts = (await t.tree()).filter((node) => node.role === "StaticText");
    const names = texts.map((node) => node.name);
    const at = names.indexOf("Read the ");
    equal("sentence", names.slice(at, at + 3), ["Read the ", "manual", " first."]);
    // The field without the focus is no fourth one.
    equal("inputs", (await nodes(t)).filter((n) => n.startsWith("textbox")).length, 3);
    // Only the rows near the visible ones exist, and each knows its place among all.
    const options = t.page.getByRole("option");
    const count = await options.count();
    if (count < 5 || count > 30) throw new Error(`${count} rows of the list exist`);
    equal("place of a row", await options.nth(2).evaluate((e) => [e.ariaPosInSet, e.ariaSetSize]),
      ["3", "10000"]);
    // An element is where the canvas shows it.
    await aligned(t, "the mirror over the canvas");
    const box = await t.page.getByRole("button", { name: "Save" }).boundingBox();
    await t.page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
    await parts(t, state({ 0: "1" }));
  }, { ...PARTS, only: undefined }],
  ["accessibility: the ready-made controls", async (t) => {
    await reads(t,
      'checkbox "Wrap lines" checked:true', 'checkbox "Trim"', 'checkbox "All files" checked:mixed',
      'checkbox "Fixed" disabled:true checked:true',
      'switch "Wi-Fi" checked:true', 'switch "Bluetooth"',
      'radiogroup "Unit"', 'radio "Degrees"', 'radio "Radians" checked:true',
      'radio "Turns" disabled:true', 'radiogroup "View"', 'radio "Columns" checked:true',
      'tab "Log" selected:true', 'tab "Problems"', 'tab "Off" disabled:true',
      'tab "main.rs" selected:true', 'button "Close"', 'slider "Gain" = 0.6000000238418579 '
      + "valuemin:0 valuemax:1", 'progressbar "Loading" valuemin:0 valuemax:100',
      'button "Closed"', 'button "Advanced" expanded:true',
      'separator "" = 130 valuemin:40 valuemax:342', 'combobox "Size" = Medium', 'combobox "City"',
      'textbox "Name" = Ada', 'textbox "User" = Ada (The name is taken) invalid:true',
      'spinbutton "Font size" = 12.5 (In points) valuemin:6 valuemax:72', 'alert "" live:assertive',
      'button "Try again"', 'button "Dismiss"', 'status "" live:polite');
    // Pressed by a screen reader, and then by a key.
    await assist(t, "checkbox", "Trim", (e) => e.click());
    await reads(t, 'checkbox "Trim" checked:true');
    await assist(t, "radio", "Degrees", (e) => e.click());
    await reads(t, 'radio "Degrees" checked:true', 'radio "Radians"');
    await assist(t, "tab", "Problems", (e) => e.click());
    await reads(t, 'tab "Log"', 'tab "Problems" selected:true');
    // It shares its value with "Trim".
    await reads(t, 'button "Closed" expanded:true');
    await assist(t, "button", "Closed", (e) => e.click());
    await reads(t, 'button "Closed"');
    // It refuses what the control refuses.
    await assist(t, "radio", "Turns", (e) => e.click());
    await t.pause(200);
    await reads(t, 'radio "Degrees" checked:true', 'radio "Turns" disabled:true');
    // The arrow keys that browsers send for a control that is not theirs.
    const key = (name) => new Function("e",
      `e.dispatchEvent(new KeyboardEvent("keydown", { key: "${name}", bubbles: true }))`);
    await t.page.getByRole("separator").first().evaluate(key("ArrowRight"));
    await until(t, "splitter", () =>
      Number(document.querySelector('[role="separator"]').ariaValueNow) > 130, true);
    await assist(t, "spinbutton", "Font size", key("ArrowUp"));
    await reads(t, 'spinbutton "Font size" = 13 (In points) valuemin:6 valuemax:72');
  }, CONTROLS],
  ["accessibility: a select and a combobox open", async (t) => {
    await assist(t, "combobox", "Size", (e) => { e.focus(); e.click(); });
    await reads(t, 'combobox "Size" = Medium expanded:true', 'option "Small"',
      'option "Medium" selected:true', 'option "Large"', 'option "Sold out" disabled:true');
    await t.press("ArrowDown");
    await focused(t, "on the lit option", ["option", "Large"]);
    await assist(t, "option", "Large", (e) => e.click());
    await reads(t, 'combobox "Size" = Large');
    await readsNo(t, 'option "Small"');
    await assist(t, "combobox", "City", (e) => e.focus());
    await t.page.keyboard.type("Ber");
    await reads(t, 'option "Bern Be" selected:true', 'option "Berlin Be"');
    await readsNo(t, 'option "Hannover');
    // The field has the focus, and points to the lit option.
    equal("role of the field", await t.run(() => document.activeElement.role), "combobox");
    await until(t, "text of the field", () => document.activeElement.value, "Ber");
    await t.press("ArrowDown");
    await until(t, "lit option", () => document.getElementById(document.activeElement
      .getAttribute("aria-activedescendant"))?.role, "option");
  }, CONTROLS],
  ["accessibility: a tree, a table, a toolbar and a menu", async (t) => {
    const save = await t.run(() => /Mac|iPhone|iPad/.test(navigator.platform) ? "⌘S" : "Ctrl+S");
    await reads(t, 'button "File"', 'toolbar ""', `button "Save" (Save ${save})`,
      'button "Print" disabled:true', 'button "Grid" pressed:true', 'tree "Files"',
      'treeitem "src" level:1 expanded:true', 'treeitem "host" level:2', 'grid "Sizes"',
      'columnheader "Name"', 'row "Cargo.toml / 1201 Remove"', 'gridcell "Cargo.toml"');
    equal("table", await t.run(() => {
      const grid = document.querySelector('[role="grid"]');
      // The header is no part of what scrolls, so the grid owns it from elsewhere.
      const header = document.getElementById(grid.getAttribute("aria-owns").split(" ")[0]);
      const rows = [header, ...grid.querySelectorAll('[role="row"]')];
      return [grid.ariaRowCount, ...rows.slice(0, 3).map((row) => row.ariaRowIndex)];
    }), ["9", "1", "2", "3"]);
    await assist(t, "columnheader", "Size", (e) => e.click());
    await until(t, "order", () => [...document.querySelectorAll('[role="columnheader"]')]
      .some((e) => ["ascending", "descending"].includes(e.ariaSort)), true);
    // Opens and closes a branch, as the arrow keys of a screen reader do.
    const arrow = { Right: "ArrowRight", Left: "ArrowLeft" };
    const press = (name) => new Function("e",
      `e.dispatchEvent(new KeyboardEvent("keydown", { key: "${arrow[name]}", bubbles: true }))`);
    await assist(t, "treeitem", "src", press("Left"));
    await readsNo(t, 'treeitem "host"');
    await assist(t, "treeitem", "src", press("Right"));
    await reads(t, 'treeitem "host" level:2');
    await assist(t, "treeitem", "docs", (e) => e.click());
    await reads(t, 'treeitem "docs" level:1 selected:true');
    await assist(t, "button", "File", (e) => e.click());
    await until(t, "menu", () => document.querySelector('[role="menu"]') !== null, true);
    equal("menu items", await t.run(() =>
      document.querySelectorAll('[role^="menuitem"]').length > 2), true);
    await t.press("ArrowDown");
    await until(t, "lit item", () => document.getElementById(document.activeElement
      .getAttribute("aria-activedescendant"))?.role.startsWith("menuitem"), true);
    await t.press("Escape");
    await until(t, "menu", () => document.querySelector('[role="menu"]') === null, true);
  }, DATA],
  ["accessibility: a dock", async (t) => {
    await reads(t, 'tablist "Files"', 'tab "Files" selected:true', 'button "Close"',
      'tab "Search"', 'tabpanel "Files"', 'tablist "lib.rs"', 'tab "lib.rs" selected:true',
      'tab "menu.rs" (Modified)', 'tabpanel "lib.rs"');
    await assist(t, "tab", "Search", (e) => e.click());
    await reads(t, 'tab "Files"', 'tab "Search" selected:true', 'tabpanel "Search"');
    // Only the open panel is there.
    equal("panels", await t.run(() =>
      document.querySelectorAll('[role="tabpanel"]').length), 2);
    // It rests, also in a debug build.
    await t.pause(300);
    const before = await t.run(() => seen.asked);
    await t.pause(500);
    equal("frames of an idle dock", await t.run(() => seen.asked) - before, 0);
  }, { ...DATA, view: "dock" }],
  ["accessibility: a dialog hides what is behind it", async (t) => {
    await reads(t, 'button "Save" (Writes the file)');
    await assist(t, "button", "Ask", (e) => e.click());
    await reads(t, 'button "No"');
    const all = await nodes(t);
    const dialog = all.filter((node) => node.startsWith("dialog") || node.startsWith("alertdialog"));
    equal("dialogs", dialog.length, 1);
    // The focus went into it, so the page has it here too, and keys arrive.
    await t.holder("rxui");
    if (!dialog[0].includes("modal:true")) throw new Error(`it is not modal: ${dialog[0]}`);
    const behind = all.filter((node) => /^(heading|slider|listbox|option|textbox|link)/.test(node));
    equal("behind it", behind, []);
    await assist(t, "button", "No", (e) => e.click());
    await reads(t, 'heading "Settings" level:1', 'button "Save" (Writes the file)');
    await readsNo(t, "dialog");
  }, PARTS],
  ["accessibility: focus in both directions", async (t) => {
    await t.run(() => document.getElementById("before").focus());
    const stops = [["link", "manual"], ["button", "Save"], ["textbox", "Name"],
      ["password", "Secret"], ["textbox", "Notes"]];
    for (const stop of stops) {
      await t.press("Tab");
      await focused(t, "after Tab", stop);
      // The page has it on the canvas or the field, never on the mirror.
      equal("mirror has the focus", await t.run((root) =>
        document.getElementById(root).contains(document.activeElement), ROOT), false);
    }
    for (const stop of stops.slice(0, -1).reverse()) {
      await t.press("Shift+Tab");
      await focused(t, "after Shift and Tab", stop);
    }
    await t.press("Shift+Tab");
    await t.focus("before");
    // From assistive technology, while the page has the focus elsewhere.
    await assist(t, "button", "Save", (e) => e.focus());
    await t.holder("rxui");
    await focused(t, "on a button", ["button", "Save"]);
    await t.press("Enter");
    await parts(t, state({ 0: "1" }));
    await assist(t, "textbox", "Name", (e) => e.focus());
    await focused(t, "on an input", ["textbox", "Name"]);
    await assist(t, "button", "Old", (e) => e.focus());
    await focused(t, "on another button", ["button", "Old"]);
    // An element that goes takes no focus with it.
    await t.press("Enter");
    await readsNo(t, 'button "Old"');
    equal("dead references", await t.run(() => {
      const id = document.activeElement.getAttribute("aria-activedescendant");
      return id !== null && document.getElementById(id) === null;
    }), false);
  }, PARTS],
  ["accessibility: the focused input is one element with its text", async (t) => {
    await assist(t, "textbox", "Name", (e) => e.focus());
    await reads(t, 'textbox "Name" = first text focused:true');
    equal("inputs", (await nodes(t)).filter((n) => n.startsWith("textbox")).length, 3);
    const field = () => {
      const { value, selectionStart, selectionEnd } = document.activeElement;
      return [value, selectionStart, selectionEnd];
    };
    await t.press("End", "!");
    await until(t, "text", field, ["first text!", 11, 11]);
    await t.press("ArrowLeft", "Shift+ArrowLeft");
    await until(t, "selection", field, ["first text!", 9, 10]);
    // A selection that a screen reader makes.
    await t.run(() => document.activeElement.setSelectionRange(0, 5));
    await t.pause(200);
    await t.press("X");
    await parts(t, state({ 3: "X text!" }));
    // Dictation, or a browser that corrects a word: only `input` tells it.
    await t.run(() => {
      const input = document.activeElement;
      input.value = "X long text!";
      input.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "insertText" }));
    });
    await parts(t, state({ 3: "X long text!" }));
    // An input method in a text that is there already.
    const devtools = await t.page.context().newCDPSession(t.page);
    await t.press("Home");
    await until(t, "caret", field, ["X long text!", 0, 0]);
    await devtools.send("Input.imeSetComposition",
      { text: "かん", selectionStart: 2, selectionEnd: 2 });
    await t.pause(200);
    await parts(t, state({ 3: "X long text!" }));
    await devtools.send("Input.insertText", { text: "漢" });
    await parts(t, state({ 3: "漢X long text!" }));
    await until(t, "text", field, ["漢X long text!", 1, 1]);
    // Several lines.
    await assist(t, "textbox", "Notes", (e) => e.focus());
    await reads(t, 'textbox "Notes" = one\ntwo focused:true multiline:true');
    await t.press("ControlOrMeta+End", "Enter", "3");
    await until(t, "text", field, ["one\ntwo\n3", 9, 9]);
  }, PARTS],
  ["accessibility: actions", async (t) => {
    // The answer is there at once.
    equal("saves", await assist(t, "button", "Save", (e) => {
      e.click();
      return document.querySelector("[aria-live]").textContent;
    }), "Saved 1 times");
    await assist(t, "link", "manual", (e) => e.click());
    await parts(t, state({ 0: "1", 1: "1" }));
    equal("volume", await assist(t, "slider", "Volume", up), "1");
    await assist(t, "button", "Tuesday", (e) => e.click());
    await parts(t, state({ 0: "1", 1: "1", 2: "1", 6: "1" }));
    await t.run(() => page.lock());
    equal("refused volume", await assist(t, "slider", "Volume", up), "1");
    await assist(t, "option", "Row 2", (e) => e.click());
    await reads(t, 'option "Row 1"', 'option "Row 2" selected:true');
  }, PARTS],
  ["accessibility: a screen reader reads through a long list", async (t) => {
    await reads(t, 'option "Row 1"');
    const seen = await t.run(async () => {
      const seen = [];
      let row = document.querySelector('[role="option"]');
      for (let i = 0; i < 60 && row; i++) {
        seen.push(row.textContent);
        row.scrollIntoView({ block: "nearest" });
        const next = `${Number(row.ariaPosInSet) + 1}`;
        const end = performance.now() + 1000;
        do {
          await new Promise((done) => setTimeout(done, 10));
          row = [...document.querySelectorAll('[role="option"]')]
            .find((e) => e.ariaPosInSet === next);
        } while (!row && performance.now() < end);
      }
      return seen;
    });
    equal("rows", seen, Array.from({ length: 60 }, (_, i) => `Row ${i}`));
    // The mirror and the canvas agree afterwards.
    await t.pause(300);
    const box = await t.page.getByRole("option", { name: "Row 59", exact: true }).boundingBox();
    await t.page.mouse.click(box.x + 20, box.y + box.height / 2);
    await reads(t, 'option "Row 59" selected:true');
  }, PARTS],
  ["accessibility: a change touches one element", async (t) => {
    await reads(t, 'option "Row 1"');
    await watch(t);
    await t.run(() => document.getElementById("before").focus());
    await t.pause(200);
    equal("changes without a change", await changes(t), []);
    // The button keeps its look, so only the text is new.
    await assist(t, "button", "Save", (e) => e.click());
    await until(t, "text", () => document.querySelector("[aria-live]").textContent, "Saved 1 times");
    await t.pause(300);
    // The text itself, or a live region stays silent.
    const all = await changes(t);
    if (all.length !== 1 || !all[0].startsWith("characterData")) {
      throw new Error(`a changed label made ${JSON.stringify(all)}`);
    }
    // The caret blinks and the pointer lights up controls.
    await assist(t, "textbox", "Name", (e) => e.focus());
    await focused(t, "on an input", ["textbox", "Name"]);
    await t.pause(300);
    await t.run(() => { seen.changes = []; });
    const { x, y } = await t.page.getByRole("button", { name: "Save" }).boundingBox();
    await t.page.mouse.move(x + 5, y + 5);
    await t.page.mouse.move(x + 5, y + 80);
    await t.pause(1100);
    equal("changes from a caret and a pointer", await changes(t), []);
  }, PARTS],
  ["accessibility: a password stays in the view", async (t) => {
    await assist(t, "textbox", "Secret", (e) => e.focus());
    await t.page.keyboard.type("hunter2");
    await parts(t, state({ 4: "hunter2" }));
    equal("field", await t.run(() => {
      const { type, value, attributes } = document.activeElement;
      return [type, value, "role" in attributes];
    }), ["password", "", false]);
    await reads(t, 'textbox "Secret" focused:true');
    const check = async (when) => {
      const values = await t.run(() =>
        [...document.querySelectorAll("input, textarea")].map((e) => e.value));
      for (const text of [await t.page.content(), JSON.stringify([await t.tree(), values])]) {
        if (text.includes("hunter2")) throw new Error(`the password is in the page ${when}`);
      }
    };
    await check("while it has the focus");
    await assist(t, "button", "Save", (e) => e.focus());
    await reads(t, 'textbox "Secret" = •••••••');
    await check("without the focus");
  }, PARTS],
  ["accessibility: the mirror follows the canvas", async (t) => {
    const style = (css) => t.run((css) => {
      document.getElementById("rxui").style.cssText += css;
    }, css);
    await reads(t, 'button "Save" (Writes the file)');
    await style("; margin: 0 auto");
    await t.page.setViewportSize({ width: 900, height: 400 });
    await aligned(t, "a centred canvas in a wider window");
    for (const position of ["fixed", "sticky"]) {
      await style(`; position: ${position}; top: 0`);
      await t.run(() => scrollTo(0, 500));
      await aligned(t, `a ${position} canvas`);
      await t.run(() => scrollTo(0, 0));
      await aligned(t, `a ${position} canvas, scrolled back`);
    }
    await style("; position: static");
    await t.run(() => {
      document.body.style.cssText = "transform: scale(2.5); transform-origin: 10px 0";
      document.querySelector('[role="button"]').click();
    });
    await aligned(t, "a scaled canvas");
    // A scroll container that is not the containing block of the mirror.
    await t.run(() => {
      document.body.style.cssText = "";
      const area = document.createElement("main");
      area.style.cssText = "height: 200px; overflow: auto";
      area.append(...document.body.children);
      document.body.append(area);
      area.scrollTop = 60;
    });
    await aligned(t, "a canvas in a scroll container");
    // Without a size there is nothing to read, and it comes back.
    await style("; display: none");
    await until(t, "elements", (root) =>
      document.getElementById(root).childElementCount, 0, ROOT);
    await style("; display: block");
    await reads(t, 'button "Save" (Writes the file)');
  }, PARTS],
  ["accessibility: scrolling settles on the exact place", async (t) => {
    await reads(t, 'option "Row 1"');
    const list = await t.page.getByRole("listbox").boundingBox();
    await t.page.mouse.move(list.x + 20, list.y + 10);
    for (let i = 0; i < 30; i++) await t.page.mouse.wheel(0, 41);
    await t.pause(500);
    // The row in the middle of the list is the one that a click there selects.
    const row = await t.run(({ x, y }) => {
      const all = [...document.querySelectorAll('[role="option"]')];
      return all.find((e) => {
        const box = e.getBoundingClientRect();
        return box.top <= y && y < box.bottom && box.left <= x;
      }).textContent;
    }, { x: list.x + 20, y: list.y + 50.5 });
    if (row === "Row 2") throw new Error("the list did not scroll");
    await t.page.mouse.click(list.x + 20, list.y + 50.5);
    await reads(t, `option "${row}" selected:true`);
  }, PARTS],
  ["accessibility: nothing is left after unmounting", async (t) => {
    await reads(t, 'button "Save" (Writes the file)');
    await t.run(() => page.unmount());
    equal("elements", await t.run(() => [...document.body.children].map((e) => e.id || e.localName)),
      ["before", "rxui", "after", "script"]);
    equal("attributes", await t.run(() => document.getElementById("rxui").getAttributeNames()
      .filter((name) => !["width", "height", "style"].includes(name))), ["id", "aria-label"]);
  }, PARTS],
  ["accessibility: switched off", async (t) => {
    equal("mirror", await t.run((root) => document.getElementById(root), ROOT), null);
    equal("role", await t.run(() => document.getElementById("rxui").hasAttribute("role")), false);
    await t.click(FIRST);
    await t.press("End", "!");
    await t.expect("first!", "second", 0);
    equal("text of the field", await t.run(() => document.activeElement.value), "");
  }, { query: "&silent", only: "cpu" }],
];
const FIRST = 25;
