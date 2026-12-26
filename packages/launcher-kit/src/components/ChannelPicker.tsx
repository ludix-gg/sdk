import { useState, type CSSProperties } from "react";
import { useChannels } from "../hooks/useChannels";
import { t } from "../i18n";
import { cn } from "./ui/cn";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "./ui/select";

export interface ChannelPickerProps {
  gameId: string;
  /** The template's window: `standard` and `compact` next to Play, `mini` a small select in the action row. */
  size?: "standard" | "compact" | "mini";
  /** E.g. while the game updates or runs. */
  disabled?: boolean;
  /** Called after the launcher took the new channel (e.g. to check it for updates). */
  onSelect?: (name: string) => void;
  className?: string;
  /** The box the player clicks. */
  triggerClassName?: string;
  triggerStyle?: CSSProperties;
}

// Radix's SelectValue takes no className, so the label span is styled from the trigger.
const TRUNCATE = "[&>span]:min-w-0 [&>span]:truncate";

const TRIGGER: Record<NonNullable<ChannelPickerProps["size"]>, string> = {
  standard: `h-9 max-w-64 min-w-36 text-sm ${TRUNCATE}`,
  compact: `h-8 max-w-56 min-w-28 text-sm ${TRUNCATE}`,
  mini: `h-7 max-w-32 min-w-0 gap-1 px-2 text-xs ${TRUNCATE}`,
};

/**
 * A small select of the game's channels, for next to Play: live and every channel this computer unlocked with an
 * invite link. Renders nothing while only one channel is available, so a player without an invite never sees it.
 */
export function ChannelPicker({ gameId, size = "standard", disabled = false, onSelect, className, triggerClassName, triggerStyle }: ChannelPickerProps) {
  const { channels, current, select } = useChannels(gameId);
  const [pending, setPending] = useState(false);
  if (channels.length < 2) return null;

  const change = async (name: string) => {
    if (name === current) return;
    setPending(true);
    try {
      await select(name);
      onSelect?.(name);
    } catch {
      // The launcher refused (the access just ended): its notice tells the player.
    } finally {
      setPending(false);
    }
  };

  return (
    <div data-channel-picker data-size={size} className={cn("inline-flex", className)}>
      <Select value={current} onValueChange={(v) => void change(v)} disabled={disabled || pending}>
        <SelectTrigger aria-label={t("channels.channel")} className={cn(TRIGGER[size], triggerClassName)} style={triggerStyle}>
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {channels.map((c) => (
            <SelectItem key={c.name} value={c.name} className={size === "mini" ? "text-xs" : undefined}>
              {c.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </div>
  );
}
