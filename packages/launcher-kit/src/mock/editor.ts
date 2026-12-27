// The console's live editor preview (spec §10b): the real page, built with `vite build --mode preview` and opened
// with `?editor=1` in a same-origin iframe, rendered from the customer's values, images, content and mock state as
// the console sends them. Only a template's preview module imports this; a production launcher never does.
import { underCdn } from "../cdn";
import { windowOf, type BlocksValue } from "../blocks";
import { checkValues, type TemplateOptions } from "../check-values";
import type { CheckError } from "../check";
import type { PublicConfig, ReleaseNoteDto } from "../core";
import type { NewsItem } from "../news/mock";
import { mockNews, mockReleaseNotes, mockWelcome } from "../news/mock";
import { setEditing, settledLayout, watchLayout, type PageLayout } from "./layout";
import { MOCK_SCENARIOS, updateBrowserMock, type MockContent, type MockScenario } from "./browser";
import { PREVIEW_WINDOWS, type PreviewWindowSize } from "./embed";
import { isLanguageId, setPreviewLanguage } from "../hooks/useLauncherLanguage";
import { registerFlags } from "../flags";
import { configureLanguages, LANGUAGES, languagesOf, launcherTextSpec } from "../i18n";

type Obj = Record<string, unknown>;

/** The template.json fields the editor reads. */
export interface EditorTemplate extends TemplateOptions {
  id: string;
  version: string;
}

/** What the editor knows about the values beyond the values themselves (`pageConfig`'s third argument). */
export interface PreviewMapping {
  /** JSON pointers into the values of media options whose file is a video; empty when none. */
  videos: ReadonlySet<string>;
}

/** Most entries a values message's `videos` may hold. */
const MAX_VIDEOS = 64;

/** A values message's `videos` (JSON pointers of media that are videos): the set, or the problems. Absent: empty. */
export function editorVideos(videos: unknown): { videos: Set<string>; errors: CheckError[] } {
  if (videos === undefined) return { videos: new Set(), errors: [] };
  if (!Array.isArray(videos) || videos.length > MAX_VIDEOS) {
    return { videos: new Set(), errors: [{ path: "/videos", message: `must be a list of at most ${MAX_VIDEOS} JSON pointers` }] };
  }
  const errors: CheckError[] = [];
  videos.forEach((v, i) => {
    if (typeof v !== "string" || !/^(\/([^~/]|~[01])*)+$/.test(v) || v.length > 512) {
      errors.push({ path: `/videos/${i}`, message: "must be a JSON pointer into the values" });
    }
  });
  return { videos: errors.length ? new Set() : new Set(videos as string[]), errors };
}

export interface PreviewEditorOptions {
  template: EditorTemplate;
  /** The page's module-level config (`src/generated/config.ts`), updated in place before each render. */
  config: Obj;
  /**
   * The template's mapping from resolved values (defaults applied) to its page config, without top-level images.
   * `gameIds`: the launcher's games in order, for a template with a `perGame` option (else empty); per-game images
   * are in the values, as data: or blob: URLs. `preview.videos`: JSON pointers into `values` (`/background`,
   * `/games/<id>/background`) of media whose file is a video (mp4 or webm); a blob: URL has no extension, so pass
   * `kind="video"` to `<BackgroundMedia>` for these.
   */
  pageConfig: (values: Obj, gameIds: readonly string[], preview: PreviewMapping) => Obj;
  /** What the core's `config()` reports for these resolved values; its `cdn` is replaced by the content's. */
  publicConfig: (values: Obj, gameIds: readonly string[]) => PublicConfig;
  /**
   * A perGame template: open game `gameId` (one of the launcher's games) on the next render
   * (`ludix-preview-select`), as a player's choice would.
   */
  onSelect?: (gameId: string) => void;
  /** Render `<App/>` afresh (a new key), so it runs its start-up again with the new config. */
  mount: () => void;
  /**
   * A page that can take changes without starting again: when nothing but these options' values changed, `update` is
   * called in place of `mount`. It must draw the page from the changed `config`.
   */
  live?: { keys: readonly string[]; update: () => void };
  /** The window in CSS pixels, for a template with its own size (no `windowSize` option): reported as is. */
  window?: { width: number; height: number };
  /** The console's window: the one sender trusted, and where messages go. Default `window.parent` when framed. */
  parent?: Window;
}

/** True when the page was opened as the console's editor preview (`?editor=1`). */
export function previewEditorFromUrl(search: string = typeof location === "undefined" ? "" : location.search): boolean {
  return new URLSearchParams(search).get("editor") === "1";
}

/** Most posts the core keeps, and the longest title (`MAX_POSTS`, `MAX_TITLE` in ludix-launcher's content.rs). */
const MAX_POSTS = 20;
const MAX_TITLE = 100;

function text(post: Obj, key: string): string | undefined {
  const v = post[key];
  if (typeof v !== "string") return undefined;
  const t = v.trim();
  return t === "" ? undefined : t;
}

function webUrl(v: string | undefined): string | undefined {
  if (!v) return undefined;
  try {
    const u = new URL(v);
    return u.protocol === "http:" || u.protocol === "https:" ? u.href : undefined;
  } catch {
    return undefined;
  }
}

/**
 * news.json (`{updatedAt, posts:[{id, title, date, url?, image?}]}`) cleaned as the core cleans it: posts without
 * an id, title or date dropped, titles cut to 100 characters, a url kept only when http(s), an image only when on
 * the CDN, at most 20 posts. Not a news.json shape: null (nothing published).
 */
export function cleanNews(news: unknown, cdn: string): NewsItem[] | null {
  if (typeof news !== "object" || news === null || !Array.isArray((news as Obj).posts)) return null;
  const out: NewsItem[] = [];
  for (const p of (news as { posts: unknown[] }).posts) {
    if (out.length >= MAX_POSTS) break;
    if (typeof p !== "object" || p === null || Array.isArray(p)) continue;
    const post = p as Obj;
    const id = text(post, "id");
    const title = text(post, "title");
    const date = text(post, "date");
    if (!id || !title || !date) continue;
    const url = webUrl(text(post, "url"));
    const image = text(post, "image");
    out.push({
      id,
      title: [...title].slice(0, MAX_TITLE).join(""),
      date,
      ...(url ? { url } : {}),
      ...(image && underCdn(cdn, image) ? { image: new URL(image).href } : {}),
    });
  }
  return out;
}

/** welcome.json (`{updatedAt, markdown}`): its Markdown, or null (nothing published). */
/**
 * The releases of a channel's notes (`notes/<channel>.json`, the console's ChannelNotes:
 * `{updatedAt, channel, releases: [{releaseId, version, publishedAt, markdown}]}`), newest first as given, at most 20;
 * a malformed release is dropped and another shape is nothing published (`[]`). Images in the Markdown are vetted
 * when rendered (`SafeMarkdown`, against the CDN).
 */
export function cleanNotes(notes: unknown): ReleaseNoteDto[] {
  const releases = (notes as { releases?: unknown } | null)?.releases;
  if (typeof notes !== "object" || notes === null || Array.isArray(notes) || !Array.isArray(releases)) return [];
  const str = (v: unknown) => typeof v === "string";
  return releases
    .filter((r): r is ReleaseNoteDto => {
      const n = r as Record<string, unknown> | null;
      return !!n && str(n.releaseId) && str(n.version) && str(n.publishedAt) && str(n.markdown);
    })
    .slice(0, 20)
    .map(({ releaseId, version, publishedAt, markdown }) => ({ releaseId, version, publishedAt, markdown }));
}

const GAME_ID = /^[a-z][a-z0-9-]{0,31}$/;
const MAX_GAMES = 20;

/**
 * The launcher's games from a values message (`games: [{id}, …]`, rail order): the ids, or the problems. A game id is
 * `^[a-z][a-z0-9-]{0,31}$`, at most 20 games, none repeated.
 */
export function editorGameIds(games: unknown): { ids: string[]; errors: CheckError[] } {
  const errors: CheckError[] = [];
  if (!Array.isArray(games) || games.length === 0) {
    return { ids: [], errors: [{ path: "/games", message: "must list the launcher's games: [{id}, …]" }] };
  }
  if (games.length > MAX_GAMES) errors.push({ path: "/games", message: `at most ${MAX_GAMES} games` });
  const ids: string[] = [];
  games.forEach((g, i) => {
    const id = typeof g === "object" && g !== null && !Array.isArray(g) ? (g as Obj).id : undefined;
    if (id === undefined) errors.push({ path: `/games/${i}`, message: "must be a game: {id}" });
    else if (typeof id !== "string" || !GAME_ID.test(id)) errors.push({ path: `/games/${i}/id`, message: "not a valid game id" });
    else if (ids.includes(id)) errors.push({ path: `/games/${i}/id`, message: "repeats an earlier game" });
    else ids.push(id);
  });
  return { ids, errors };
}

/**
 * Each game's content from a content message (`games: {<id>: {news?, welcome?, notes?}}`), cleaned like the
 * launcher's: an entry for every one of `ids` (a game without content, or a part left out, is nothing published);
 * entries for other ids are dropped.
 */
export function cleanGameContent(games: unknown, ids: readonly string[], cdn: string): NonNullable<MockContent["games"]> {
  const given = typeof games === "object" && games !== null && !Array.isArray(games) ? (games as Obj) : {};
  const out: NonNullable<MockContent["games"]> = {};
  for (const id of ids) {
    const g = Object.hasOwn(given, id) && typeof given[id] === "object" && given[id] !== null ? (given[id] as Obj) : {};
    out[id] = { news: cleanNews(g.news, cdn), welcome: cleanWelcome(g.welcome), notes: cleanNotes(g.notes) };
  }
  return out;
}

/** The games a launcher with one is shown with, to see its game list. */
const SAMPLE_GAMES: Record<string, Obj> = { "sample-2": { name: "Vega Rift", accent: "#b45cff" }, "sample-3": { name: "Iron Halcyon", accent: "#ff8a1f" } };

/** Start-up dialogs the console editor has opened (`ludix-preview-state` `whatsnew`). */
const openNotices = new Set<string>();

/**
 * Whether a preview build may open a start-up dialog (`welcome`, `whatsnew`): its URL flag is `1` (the site's live
 * previews), or the console editor asked for it. A launcher build doesn't ask: it always may.
 */
export function previewNoticeOpen(flag: "welcome" | "whatsnew", search: string = typeof location === "undefined" ? "" : location.search): boolean {
  return new URLSearchParams(search).get(flag) === "1" || openNotices.has(flag);
}

export function cleanWelcome(welcome: unknown): string | null {
  if (typeof welcome !== "object" || welcome === null) return null;
  const md = (welcome as Obj).markdown;
  return typeof md === "string" ? md : null;
}

function usualWindow(size: unknown) {
  return { ...PREVIEW_WINDOWS[typeof size === "string" && Object.hasOwn(PREVIEW_WINDOWS, size) ? (size as PreviewWindowSize) : "standard"] };
}

/** Countdowns that hide when they end, as if they were still running, or had ended. */
function setCountdowns(page: unknown, running: boolean): void {
  const at = new Date(Date.now() + (running ? 3.5 : -1) * 86_400_000).toISOString().replace(/\.\d+Z$/, "Z");
  for (const b of Object.values((page as BlocksValue | undefined)?.blocks ?? {})) {
    if (b.type === "countdown" && b.settings?.hideWhenEnded === true) b.settings = { ...b.settings, at };
  }
}

let flags: Promise<void> | undefined;
let flagsLoaded = false;

/** Every flag's picture, loaded the first time a look shows flags: the customer can pick any. */
function loadFlags(): Promise<void> {
  return (flags ??= import("../flag-data/flags.json").then(
    (m) => {
      registerFlags(m.default);
      flagsLoaded = true;
    },
    () => void (flags = undefined), // the names show without flags; tried again on the next values
  ));
}

/**
 * Drive the page from the console. Trusted messages only (same origin, from `parent`):
 *
 * - `{type: "ludix-preview-values", values, images?, videos?, language?}`: every option's value; `images` (key → data:
 *   or blob: URL) replaces image and media values; `videos` (JSON pointers into the values, e.g. `/background` or
 *   `/games/<id>/background`) names the media that are videos, passed to `pageConfig` as `{videos: Set}`. Checked with `checkValues` (a missing required image is allowed: the page renders
 *   without it); errors are posted as `{type: "ludix-preview-invalid", errors}` and the last good render stays.
 *   Good values update `config` and the mock's config and remount the page, then `{type: "ludix-preview-applied"}`
 *   is posted. `language` (`en`, `he`, `es`, `pt-BR`) shows the launcher in that language, as the player's choice;
 *   without it, the usual order (no choice: the browser's language, else the template's fallback).
 * - `{type: "ludix-preview-content", news?, welcome?, cdn?}`: the CDN's news.json and welcome.json; absent means
 *   nothing published. `cdn` (the customer's CDN base URL) decides which news and welcome images show.
 * - `{type: "ludix-preview-content", ..., notes?}` also takes the channel's release notes (ChannelNotes,
 *   `cleanNotes`); absent means none published.
 * - `{type: "ludix-preview-state", state}`: the update scenario (ready, updating, error, launcher-update), `invited`
 *   (ready, for a player who unlocked Beta with an invite link: the channel picker and Settings → Game show it), or
 *   `whatsnew`: ready, with the "What's new" dialog open on the newest notes (again after each render, until
 *   another state is sent).
 *
 * - `{type: "ludix-preview-state", state: "offline"}`: ready, with the server down.
 *
 * A template of blocks (`ready` says `blocks: true`) also takes:
 *
 * - `{type: "ludix-preview-edit", on}`: while on, blocks with nothing to show keep a small box, and `{type:
 *   "ludix-preview-layout", window, buttons?, areas, blocks}` (`PageLayout`, in page pixels) is posted now and after each
 *   change to it.
 * - `{type: "ludix-preview-show", show}`: block type (`news`, `welcome`, `releaseNotes`, `channels`, `countdown`, `games`) →
 *   true to see it with content (a sample when there is none; `games`: sample games beside the only one) or false to see
 *   the page without it (`games`: with the chosen one alone); a type left out shows what there is. Replaces the last one.
 * - `{type: "ludix-preview-measure", id}`: answered once with a `ludix-preview-layout` that has this `id`, when the page
 *   stands still.
 *
 * and, when the template gives `live`, is changed in place by values that differ only in those options.
 *
 * `{type: "ludix-preview-action", action: "play" | "open", url?}` is posted when Play or a link is used: nothing opens.
 *
 * Nothing renders before the first good values. `{type: "ludix-preview-ready", template, templateVersion, editor:
 * true, window, languages, launcherText?}` (`languages`: the ids `language` takes, in picker order; `launcherText`,
 * only when the template has a `launcherText` option: `launcherTextSpec()`, the built-in texts the console's
 * "Launcher text" section shows and checks against) is posted at once (so the console knows to send), and again once
 * a render with another window
 * size is on the page. `ludix-preview-applied` follows each render; with a `languages` option it has `languages`, the ids
 * `language` takes from then on. Returns a function that stops listening.
 */
export function installPreviewEditor({
  template,
  config,
  pageConfig,
  publicConfig,
  mount,
  live,
  onSelect,
  parent,
  window: ownWindow,
}: PreviewEditorOptions): () => void {
  const target = parent ?? (window.parent !== window ? window.parent : undefined);
  const options = new Map(template.options.map((o) => [o.key as string, o]));
  const imageKeys = template.options.filter((o) => o.type === "image" || o.type === "icon" || o.type === "media").map((o) => o.key as string);
  const perGameKey = template.options.find((o) => o.type === "perGame")?.key as string | undefined;
  const perGame = perGameKey !== undefined;
  const launcherText = template.options.some((o) => o.type === "launcherText") ? launcherTextSpec() : undefined;
  const ownLanguages = template.options.some((o) => o.type === "languages");
  const blocksKey = template.options.find((o) => o.type === "blocks")?.key as string | undefined;
  const post = (m: Obj) => target?.postMessage(m, location.origin);
  /** The window the values ask for. */
  const windowNow = () => {
    if (ownWindow) return { ...ownWindow };
    const size = resolved ? resolved.windowSize : options.get("windowSize")?.default;
    return blocksKey ? windowOf(resolved?.[blocksKey], size) : usualWindow(size);
  };
  const ready = () =>
    post({
      type: "ludix-preview-ready",
      template: template.id,
      templateVersion: template.version,
      editor: true,
      window: windowNow(),
      languages: LANGUAGES.map((l) => l.id),
      ...(blocksKey ? { blocks: true } : {}),
      ...(launcherText ? { launcherText } : {}),
    });

  let resolved: Obj | undefined; // the last good values, defaults applied
  let gameIds: string[] = []; // with them, the launcher's games (perGame templates)
  let selected: string | undefined; // the game the console asked to show
  let content: Obj = {}; // the last content message
  let cdn: string | undefined;
  let videos: ReadonlySet<string> = new Set();
  let show: Obj = {}; // block type → sample content (true) or nothing (false)
  let shownFor = ""; // the language and games of the page as it is
  let stopWatching: (() => void) | undefined;
  let postedSize = JSON.stringify(windowNow());
  let observer: MutationObserver | undefined;
  openNotices.clear();
  updateBrowserMock({ content: { news: null, welcome: null, notes: [] } });

  /** What was published for the blocks of `type`, or a sample when there is none, or nothing: as the console asked. */
  const samples = <T,>(type: string, own: T, none: T, sample: () => T): T =>
    show[type] === false ? none : show[type] === true && (own === null || (Array.isArray(own) && own.length === 0)) ? sample() : own;
  type Content = Pick<MockContent, "news" | "welcome" | "notes">;
  const withSamples = ({ news = null, welcome = null, notes = [] }: Content): Content => ({
    news: samples<Content["news"]>("news", news, null, mockNews),
    welcome: samples<Content["welcome"]>("welcome", welcome, null, mockWelcome),
    notes: samples<Content["notes"]>("releaseNotes", notes, [], mockReleaseNotes),
  });

  /** The games the page shows, and the values with them. */
  const shownGames = (): readonly string[] => {
    if (show.games === true && gameIds.length === 1) return [...gameIds, ...Object.keys(SAMPLE_GAMES)];
    if (show.games === false && gameIds.length > 1) return [selected !== undefined && gameIds.includes(selected) ? selected : gameIds[0]!];
    return gameIds;
  };
  const shownValues = (values: Obj): Obj => {
    const next = structuredClone(values);
    if (perGameKey && shownGames().length > gameIds.length) next[perGameKey] = { ...(next[perGameKey] as Obj | undefined), ...structuredClone(SAMPLE_GAMES) };
    return next;
  };

  /** `config` from the last good values. */
  const configure = () => {
    if (!resolved) return;
    const next = shownValues(resolved);
    if (blocksKey && typeof show.countdown === "boolean") setCountdowns(next[blocksKey], show.countdown);
    Object.assign(config, pageConfig(next, shownGames(), { videos }));
    for (const k of imageKeys) {
      if (options.get(k)?.type === "icon") continue; // an icon is not part of the page
      if (typeof next[k] === "string") config[k] = next[k];
      else delete config[k];
    }
  };

  const render = () => {
    if (!resolved) return;
    const pc = publicConfig(shownValues(resolved), shownGames());
    const base = cdn ?? pc.cdn;
    // A page with one game asks for the launcher's own content: that is this game's.
    const only = perGame && shownGames().length === 1 ? (content.games as Obj | undefined)?.[shownGames()[0]!] : undefined;
    const own = (only ?? content) as Obj;
    updateBrowserMock({
      config: { ...pc, cdn: base },
      // The notes are served fresh (unseen) on every render, so an open "What's new" shows again.
      content: {
        ...withSamples({ news: cleanNews(own.news, base), welcome: cleanWelcome(own.welcome), notes: cleanNotes(own.notes) }),
        games: perGame ? Object.fromEntries(Object.entries(cleanGameContent(content.games, shownGames(), base)).map(([id, c]) => [id, withSamples(c)])) : {},
      },
      invited: show.channels === true,
    });
    if (selected !== undefined && shownGames().includes(selected)) onSelect?.(selected);
    const before = document.querySelector("button[data-state]");
    mount();
    const size = JSON.stringify(windowNow());
    if (size === postedSize) return;
    postedSize = size;
    // Once the new page's Play button (not the old page's) is in the document.
    observer?.disconnect();
    const done = () => {
      const b = document.querySelector("button[data-state]");
      if (!b || b === before) return false;
      observer?.disconnect();
      observer = undefined;
      ready();
      return true;
    };
    setTimeout(() => {
      if (done()) return;
      observer = new MutationObserver(() => void done());
      observer.observe(document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: ["data-state"] });
    }, 0);
  };

  const onValues = (d: Obj) => {
    const errors: CheckError[] = [];
    const images = d.images ?? {};
    if (typeof images !== "object" || images === null || Array.isArray(images)) {
      errors.push({ path: "/images", message: "images must be an object" });
    } else {
      for (const k of Object.keys(images)) {
        if (!imageKeys.includes(k)) errors.push({ path: `/images/${k}`, message: "not an image option" });
      }
    }
    const games = perGame ? editorGameIds(d.games) : { ids: [], errors: [] };
    errors.push(...games.errors);
    const media = editorVideos(d.videos);
    errors.push(...media.errors);
    const values = d.values;
    const merged: Obj =
      typeof values === "object" && values !== null && !Array.isArray(values) && !errors.length
        ? { ...(values as Obj), ...(images as Obj) }
        : (values as Obj);
    // Images the owner has not picked yet are not errors in the preview (top-level and per game).
    const problems = checkValues(template, merged, { skipMissingImages: true, ...(perGame && !games.errors.length ? { gameIds: games.ids } : {}) });
    // A page that lost its Play button is still shown: the customer is in the middle of changing it.
    errors.push(...problems.filter((e) => !(blocksKey && e.path.startsWith(`/values/${blocksKey}/sizes/`) && e.message.startsWith("needs a "))));
    // Display only: the language the preview shows, as if the player chose it. Never part of the values.
    const offered = languagesOf(ownLanguages ? merged?.languages : undefined).map((l) => l.id);
    if (d.language !== undefined && !offered.includes(d.language as string)) {
      errors.push({ path: "/language", message: `must be one of ${offered.join(", ")}` });
    }
    if (errors.length) {
      post({ type: "ludix-preview-invalid", errors });
      return;
    }
    const next: Obj = structuredClone(merged);
    for (const o of template.options) {
      if (next[o.key as string] === undefined && Object.hasOwn(o, "default")) next[o.key as string] = structuredClone(o.default);
    }
    const before = resolved;
    const now = JSON.stringify([d.language ?? null, games.ids]);
    const same = (k: string) => JSON.stringify(before?.[k]) === JSON.stringify(next[k]);
    const inPlace = !!live && !!before && now === shownFor && template.options.every((o) => live.keys.includes(o.key as string) || same(o.key as string));
    shownFor = now;
    resolved = next;
    gameIds = games.ids;
    videos = media.videos;
    configure();
    if (ownLanguages) configureLanguages(next.languages);
    if (ownLanguages && (next.languages as Obj | undefined)?.flags === true && !flagsLoaded) void loadFlags().then(render);
    if (inPlace) {
      const pc = publicConfig(shownValues(next), shownGames());
      updateBrowserMock({ config: { ...pc, cdn: cdn ?? pc.cdn } });
      live.update();
      if (JSON.stringify(windowNow()) !== postedSize) {
        postedSize = JSON.stringify(windowNow());
        ready();
      }
    } else {
      setPreviewLanguage(isLanguageId(d.language) ? d.language : undefined);
      render();
    }
    post({ type: "ludix-preview-applied", ...(ownLanguages ? { languages: offered } : {}) });
  };

  const onContent = (d: Obj) => {
    content = d;
    if (typeof d.cdn === "string" && /^https?:\/\/\S+$/.test(d.cdn)) cdn = d.cdn.replace(/\/+$/, "");
    render();
  };

  const onState = (d: Obj) => {
    if (d.state === "whatsnew" || d.state === "offline") {
      openNotices[d.state === "whatsnew" ? "add" : "delete"]("whatsnew");
      updateBrowserMock({ scenario: "ready", offline: d.state === "offline" });
    } else if (MOCK_SCENARIOS.includes(d.state as MockScenario)) {
      openNotices.delete("whatsnew");
      updateBrowserMock({ scenario: d.state as MockScenario, offline: false });
    } else return;
    render();
  };

  const onSelectMessage = (d: Obj) => {
    if (!perGame || typeof d.gameId !== "string") return;
    if (!resolved) {
      if (GAME_ID.test(d.gameId)) selected = d.gameId; // checked against the games once they come
      return;
    }
    if (!gameIds.includes(d.gameId)) return;
    selected = d.gameId;
    configure();
    render();
  };

  const tellLayout = (layout: PageLayout, more: Obj = {}) => post({ type: "ludix-preview-layout", ...more, window: windowNow(), ...layout });
  const onEdit = (d: Obj) => {
    stopWatching?.();
    stopWatching = undefined;
    setEditing(d.on === true);
    if (d.on === true) stopWatching = watchLayout((l) => tellLayout(l));
  };
  const onShow = (d: Obj) => {
    show = typeof d.show === "object" && d.show !== null ? (d.show as Obj) : {};
    configure();
    render();
  };

  const onMessage = (e: MessageEvent) => {
    if (!target || e.origin !== location.origin || e.source !== target) return;
    const d: unknown = e.data;
    if (typeof d !== "object" || d === null) return;
    const m = d as Obj;
    if (m.type === "ludix-preview-values") onValues(m);
    else if (m.type === "ludix-preview-content") onContent(m);
    else if (m.type === "ludix-preview-state") onState(m);
    else if (m.type === "ludix-preview-select") onSelectMessage(m);
    else if (!blocksKey) return;
    else if (m.type === "ludix-preview-edit") onEdit(m);
    else if (m.type === "ludix-preview-show") onShow(m);
    else if (m.type === "ludix-preview-measure") void settledLayout().then((l) => tellLayout(l, { id: m.id }));
  };
  updateBrowserMock({ onAction: (a) => post({ type: "ludix-preview-action", ...a }) });
  window.addEventListener("message", onMessage);
  ready();

  return () => {
    window.removeEventListener("message", onMessage);
    observer?.disconnect();
    stopWatching?.();
    setEditing(false);
    openNotices.clear();
  };
}
