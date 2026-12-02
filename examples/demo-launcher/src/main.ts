import { isTauri } from "@tauri-apps/api/core";
import { relaunch } from "@tauri-apps/plugin-process";
import {
  game,
  games,
  launcher,
  LudixError,
  type Game,
  type GameInfo,
  type GameState,
  type SyncEvent,
} from "@ludix/sdk";

// ---------------------------------------------------------------------------------------------
// Small DOM helpers
// ---------------------------------------------------------------------------------------------

function $(id: string): HTMLElement {
  const el = document.getElementById(id);
  if (!el) throw new Error(`#${id} missing`);
  return el;
}

function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props: { class?: string; text?: string; title?: string } = {},
  ...children: (Node | string)[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  if (props.class) el.className = props.class;
  if (props.text !== undefined) el.textContent = props.text;
  if (props.title) el.title = props.title;
  el.append(...children);
  return el;
}

function bytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  if (n < 1024 * 1024 * 1024) return `${(n / 1024 / 1024).toFixed(1)} MB`;
  return `${(n / 1024 / 1024 / 1024).toFixed(2)} GB`;
}

function errorText(e: unknown): string {
  if (e instanceof LudixError) {
    switch (e.kind) {
      case "Cancelled":
        return "Cancelled.";
      case "GameRunning":
        return "Close the game before updating.";
      case "Busy":
        return "Another operation is in progress.";
      case "Network":
        return `Network problem: ${e.message}`;
      case "BadSignature":
        return "The download failed its signature check.";
      case "DiskFull":
        return "Not enough disk space.";
      case "FileLocked":
        return "A game file is in use by another program.";
      default:
        return `${e.kind}: ${e.message}`;
    }
  }
  return String(e);
}

function toast(text: string, tone: "info" | "ok" | "warn" = "info"): void {
  const t = h("div", { class: `toast ${tone}`, text });
  $("toasts").append(t);
  setTimeout(() => t.classList.add("leaving"), 4200);
  setTimeout(() => t.remove(), 4600);
}

// ---------------------------------------------------------------------------------------------
// Game cards
// ---------------------------------------------------------------------------------------------

const STATE_LABEL: Record<GameState | "offline", string> = {
  idle: "Idle",
  checking: "Checking",
  updating: "Updating",
  running: "Running",
  offline: "Offline",
};

interface Card {
  root: HTMLElement;
  setState(s: GameState | "offline"): void;
}

function gameCard(info: GameInfo, g: Game | null): Card {
  const badge = h("span", { class: "badge" });
  const message = h("p", { class: "message", text: g ? "Not checked yet." : "Start the app with Tauri to manage this game." });
  const fill = h("div", { class: "fill" });
  const bar = h("div", { class: "progress", title: "Download progress" }, fill);
  bar.hidden = true;

  const btn = (label: string, cls = "") => h("button", { class: `btn ${cls}`.trim(), text: label });
  const check = btn("Check");
  const update = btn("Update", "primary");
  const cancel = btn("Cancel");
  const repair = btn("Repair");
  const play = btn("Play", "play");
  const all = [check, update, cancel, repair, play];

  const root = h(
    "article",
    { class: "card" },
    h(
      "div",
      { class: "card-head" },
      h("div", {}, h("h2", { text: info.id }), h("p", { class: "meta", text: `${info.project} · ${info.channel}` })),
      badge,
    ),
    message,
    bar,
    h("div", { class: "actions" }, ...all),
  );

  const setState = (s: GameState | "offline") => {
    badge.className = `badge ${s}`;
    badge.textContent = STATE_LABEL[s];
    const idle = s === "idle";
    check.disabled = !(idle || s === "running");
    update.disabled = !idle;
    repair.disabled = !idle;
    cancel.disabled = !(s === "checking" || s === "updating");
    play.disabled = !idle || !info.launchable;
  };
  setState("offline");
  if (!g) return { root, setState };

  const say = (text: string, tone: "" | "ok" | "warn" = "") => {
    message.textContent = text;
    message.className = `message ${tone}`.trim();
  };

  const onSync = (verb: string) => (e: SyncEvent) => {
    switch (e.event) {
      case "checking":
        say(`${verb}: checking…`);
        break;
      case "planned":
        bar.hidden = e.data.downloadFiles === 0;
        fill.style.width = "0%";
        say(`${verb}: ${e.data.downloadFiles} files, ${bytes(e.data.downloadBytes)} to download`);
        break;
      case "progress": {
        const pct = e.data.totalBytes > 0 ? (100 * e.data.doneBytes) / e.data.totalBytes : 100;
        fill.style.width = `${pct.toFixed(1)}%`;
        say(`${verb}: ${bytes(e.data.doneBytes)} of ${bytes(e.data.totalBytes)}`);
        break;
      }
      case "deleting":
        say(`${verb}: removing ${e.data.path}`);
        break;
      default:
        break; // `done` is handled by the returned promise; unknown kinds are ignored
    }
  };

  const run = async (op: () => Promise<string>) => {
    try {
      say(await op(), "ok");
    } catch (e) {
      say(errorText(e), e instanceof LudixError && e.kind === "Cancelled" ? "" : "warn");
    } finally {
      bar.hidden = true;
    }
  };

  check.onclick = () =>
    run(async () => {
      say("Checking…");
      const r = await g.check();
      switch (r.status) {
        case "upToDate":
          return "Up to date.";
        case "updateAvailable":
          return `Version ${r.version} available: ${r.downloadFiles} files, ${bytes(r.downloadBytes)}.`;
        case "stale":
          return "The CDN served an older release than seen before; try again shortly.";
      }
    });
  const sync = (repairing: boolean) =>
    run(async () => {
      const verb = repairing ? "Repair" : "Update";
      const r = await (repairing ? g.repair(onSync(verb)) : g.update(onSync(verb)));
      switch (r.status) {
        case "upToDate":
          return "Up to date.";
        case "updated":
          return `${repairing ? "Repaired" : "Updated"} to ${r.version}.`;
        case "stale":
          return "The CDN served an older release than seen before; try again shortly.";
      }
    });
  update.onclick = () => sync(false);
  repair.onclick = () => sync(true);
  cancel.onclick = () => void g.cancel().catch((e) => say(errorText(e), "warn"));
  play.onclick = () =>
    void g.launch().then(
      () => say("Running."),
      (e) => say(errorText(e), "warn"),
    );

  void (async () => {
    // Listen first, then read the current state. A state event that arrives while
    // `status()` is in flight is newer than its result, so that result is dropped.
    let live = false;
    try {
      await g.onState((s) => {
        live = true;
        setState(s);
      });
      await g.onExit((code) => {
        toast(`${info.id} exited with code ${code ?? "(signal)"}`, code === 0 ? "ok" : "warn");
        say(`Last exit code: ${code ?? "killed by a signal"}.`);
      });
    } catch (e) {
      say(`Cannot follow this game's state: ${String(e)}`, "warn");
      return;
    }
    try {
      const s = await g.status();
      if (!live) setState(s);
    } catch (e) {
      say(errorText(e), "warn");
    }
  })();
  return { root, setState };
}

// ---------------------------------------------------------------------------------------------
// Launcher self-update banner
// ---------------------------------------------------------------------------------------------

async function launcherBanner(): Promise<void> {
  const banner = $("launcher-banner");
  let update;
  try {
    update = await launcher.check();
  } catch (e) {
    // No launcher channel configured: nothing to offer.
    if (e instanceof LudixError && e.kind === "NotConfigured") return;
    banner.hidden = false;
    banner.className = "banner warn";
    banner.replaceChildren(h("span", { text: `Launcher update check failed. ${errorText(e)}` }));
    return;
  }
  if (!update.available) return;

  const fill = h("div", { class: "fill" });
  const bar = h("div", { class: "progress" }, fill);
  bar.hidden = true;
  const status = h("span", { class: "banner-status" });
  const install = h("button", { class: "btn primary", text: "Install and restart" });
  install.onclick = async () => {
    install.disabled = true;
    bar.hidden = false;
    try {
      const installed = await launcher.install((p) => {
        if (p.total) fill.style.width = `${((100 * p.downloaded) / p.total).toFixed(1)}%`;
        status.textContent = p.total ? `${bytes(p.downloaded)} of ${bytes(p.total)}` : bytes(p.downloaded);
      });
      if (installed) {
        status.textContent = "Installed, restarting…";
        await relaunch();
      } else {
        status.textContent = "Already up to date.";
        bar.hidden = true;
      }
    } catch (e) {
      status.textContent = errorText(e);
      install.disabled = false;
      bar.hidden = true;
    }
  };
  banner.hidden = false;
  banner.className = "banner";
  banner.replaceChildren(
    h(
      "div",
      { class: "banner-text" },
      h("strong", { text: `Launcher ${update.version} is available` }),
      h("span", { class: "notes", text: update.notes ?? "" }),
      status,
    ),
    bar,
    install,
  );
}

// ---------------------------------------------------------------------------------------------
// Start
// ---------------------------------------------------------------------------------------------

async function main(): Promise<void> {
  const list = $("games");
  if (!isTauri()) {
    const notice = $("notice");
    notice.hidden = false;
    notice.replaceChildren(
      h("strong", { text: "Not running inside Tauri. " }),
      "This is the demo launcher's page in a plain browser, so the Ludix plugin is not available. Run ",
      h("code", { text: "pnpm tauri dev" }),
      " in examples/demo-launcher to use it.",
    );
    const sample = (id: string, project: string): GameInfo => ({
      id,
      project,
      channel: "live",
      installDir: "",
      launchable: true,
      allowExtraArgs: false,
    });
    list.replaceChildren(gameCard(sample("alpha", "prj_alpha"), null).root, gameCard(sample("beta", "prj_beta"), null).root);
    return;
  }

  try {
    const infos = await games();
    if (infos.length === 0) list.replaceChildren(h("p", { class: "empty", text: "No games configured in plugins.ludix." }));
    else list.replaceChildren(...infos.map((info) => gameCard(info, game(info.id)).root));
  } catch (e) {
    list.replaceChildren(h("p", { class: "empty", text: `Could not list games. ${errorText(e)}` }));
  }
  await launcherBanner();
}

void main();
