import { useEffect, useState, type ReactNode } from "react";
import { isTauri } from "@tauri-apps/api/core";
import { core } from "../core";
import { useWelcome } from "../hooks/useContent";
import { SafeMarkdown } from "../markdown";

export interface WelcomeProps {
  /** The Markdown to show; without it the launcher's welcome message is fetched. */
  markdown?: string;
  /** The CDN images must come from; default the baked one (none outside Tauri: no images). */
  cdn?: string;
  /** Shown while loading and when there is no message. */
  fallback?: ReactNode;
  className?: string;
}

function useCdn(override: string | undefined): string {
  const [cdn, setCdn] = useState("");
  useEffect(() => {
    if (override !== undefined || !isTauri()) return;
    let live = true;
    core.config().then(
      (c) => live && setCdn(c.cdn),
      () => {},
    );
    return () => {
      live = false;
    };
  }, [override]);
  return override ?? cdn;
}

function Shown({ markdown, cdn, fallback, className }: { markdown: string; cdn: string; fallback?: ReactNode; className?: string }) {
  if (markdown.trim() === "") return <>{fallback ?? null}</>;
  return <SafeMarkdown markdown={markdown} cdn={cdn} className={className} />;
}

function Fetched({ cdn, fallback, className }: Omit<WelcomeProps, "markdown">) {
  const { markdown } = useWelcome();
  return <Shown markdown={markdown} cdn={useCdn(cdn)} fallback={fallback} className={className} />;
}

/** The launcher's welcome message, as safe Markdown. Renders `fallback` (or nothing) while loading or empty. */
export function Welcome({ markdown, cdn, fallback, className }: WelcomeProps) {
  return markdown === undefined ? (
    <Fetched cdn={cdn} fallback={fallback} className={className} />
  ) : (
    <ShownWithCdn markdown={markdown} cdn={cdn} fallback={fallback} className={className} />
  );
}

function ShownWithCdn({ markdown, cdn, fallback, className }: WelcomeProps & { markdown: string }) {
  return <Shown markdown={markdown} cdn={useCdn(cdn)} fallback={fallback} className={className} />;
}
