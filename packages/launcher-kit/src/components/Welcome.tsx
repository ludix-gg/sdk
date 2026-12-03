import type { ReactNode } from "react";
import { useCdn } from "../hooks/useCdn";
import { useWelcome } from "../hooks/useContent";
import { SafeMarkdown } from "../markdown";

export interface WelcomeProps {
  /** The Markdown to show; without it the launcher's welcome message is fetched. */
  markdown?: string;
  /** Without `markdown`: this game's welcome message instead of the launcher's. */
  gameId?: string;
  /** The CDN images must come from; default the baked one (none outside Tauri: no images). */
  cdn?: string;
  /** Shown while loading and when there is no message. */
  fallback?: ReactNode;
  className?: string;
}

function Shown({ markdown, cdn, fallback, className }: { markdown: string; cdn: string; fallback?: ReactNode; className?: string }) {
  if (markdown.trim() === "") return <>{fallback ?? null}</>;
  return <SafeMarkdown markdown={markdown} cdn={cdn} className={className} />;
}

function Fetched({ gameId, cdn, fallback, className }: Omit<WelcomeProps, "markdown">) {
  const { markdown } = useWelcome({ gameId });
  return <Shown markdown={markdown} cdn={useCdn(cdn)} fallback={fallback} className={className} />;
}

/** The launcher's (or a game's) welcome message, as safe Markdown. Renders `fallback` (or nothing) while loading or empty. */
export function Welcome({ markdown, gameId, cdn, fallback, className }: WelcomeProps) {
  return markdown === undefined ? (
    <Fetched gameId={gameId} cdn={cdn} fallback={fallback} className={className} />
  ) : (
    <ShownWithCdn markdown={markdown} cdn={cdn} fallback={fallback} className={className} />
  );
}

function ShownWithCdn({ markdown, cdn, fallback, className }: WelcomeProps & { markdown: string }) {
  return <Shown markdown={markdown} cdn={useCdn(cdn)} fallback={fallback} className={className} />;
}
