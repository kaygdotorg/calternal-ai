/** Which mark stands for an agent, from the icon token its plugin declares. */
import { ICONS, type IconName } from "../icons";

/** A provider that has its own glyph and tint. */
export type Provider = "claude" | "codex" | "gemini" | "local";

/** The properties of `Mark` that draw an agent's mark. */
export type MarkProps = { provider: Provider } | { emoji: IconName };

/** An agent's mark: the provider's own for a known token, the declared glyph on a tint for another icon of the set, and the local-model mark when there is none. */
export function agentMark(icon: string | null | undefined): MarkProps {
  if (icon === "claude" || icon === "codex" || icon === "gemini") return { provider: icon };
  if (icon && icon in ICONS && icon !== "terminal") return { emoji: icon as IconName };
  return { provider: "local" };
}
