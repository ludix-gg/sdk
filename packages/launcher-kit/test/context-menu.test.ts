// The release launchers' right-click rule (tauri-plugin-ludix's context-menu.js, installed as a webview init script),
// run here against the DOM: no browser menu, except where a player types.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { beforeAll, describe, expect, it } from "vitest";

const SCRIPT = readFileSync(join(__dirname, "..", "..", "..", "crates", "tauri-plugin-ludix", "src", "context-menu.js"), "utf8");

beforeAll(() => {
  // eslint-disable-next-line no-new-func
  new Function(SCRIPT)();
  new Function(SCRIPT)(); // twice (a remount): one listener
});

function rightClick(el: Element | Node): boolean {
  document.body.append(el);
  const e = new MouseEvent("contextmenu", { bubbles: true, cancelable: true, composed: true });
  el.dispatchEvent(e);
  el.parentNode?.removeChild(el);
  return e.defaultPrevented;
}

function make(html: string): Element {
  const t = document.createElement("template");
  t.innerHTML = html;
  return t.content.firstElementChild!;
}

describe("the launcher's right-click menu", () => {
  it.each([
    ["a plain element", "<div>News</div>"],
    ["a button", "<button>Play</button>"],
    ["an image", '<img alt="">'],
    ["a link", '<a href="https://x">x</a>'],
    ["a checkbox", '<input type="checkbox">'],
    ["a range", '<input type="range">'],
    ["a disabled text field", "<input disabled>"],
    ["contenteditable=false", '<div contenteditable="false">x</div>'],
  ])("is gone on %s", (_, html) => {
    expect(rightClick(make(html))).toBe(true);
  });

  it.each([
    ["a text field", "<input>"],
    ["an explicit text field", '<input type="text">'],
    ["a password field", '<input type="password">'],
    ["a search field", '<input type="search">'],
    ["a read-only field (copying an invite link)", "<input readonly>"],
    ["a text area", "<textarea></textarea>"],
    ["editable content", '<div contenteditable="true">x</div>'],
  ])("stays on %s", (_, html) => {
    expect(rightClick(make(html))).toBe(false);
  });

  it("stays inside editable content's children", () => {
    const box = make('<div contenteditable=""><p><b>bold</b></p></div>');
    document.body.append(box);
    const e = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
    box.querySelector("b")!.dispatchEvent(e);
    box.remove();
    expect(e.defaultPrevented).toBe(false);
  });

  it("leaves the page's own handlers running", () => {
    let seen = 0;
    const el = make("<div>x</div>");
    el.addEventListener("contextmenu", () => seen++);
    expect(rightClick(el)).toBe(true);
    expect(seen).toBe(1);
  });
});
