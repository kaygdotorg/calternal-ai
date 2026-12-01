/**
 * The data of the app's Chat elements (docs/ui-elements.md). An element is drawn natively by each platform: the browser by the Svelte components beside this file, the Apple apps by SwiftUI views over the same fields.
 * Plugins supply data through their declarations and draw nothing.
 */

/** Who an entry is from. */
export interface EntryAuthor {
  /** The visible name. */
  name: string;
  /** A person (initials), an agent (its provider's mark) or an outside change nobody vouches for. */
  kind: "person" | "agent" | "outside";
  /** The agent's provider icon, a token of the icon set; an unknown or absent one draws a plain agent mark. */
  icon?: string | null;
  /** The person who asked the agent. */
  askedBy?: string;
}

/** The passage an entry answers. */
export interface QuoteData {
  /** Who wrote the quoted entry. */
  author: string;
  /** The quoted words; the element draws at most three lines. */
  text: string;
}

/** Where a tool step stands. `stopped` is a step the run ended before it reported a result. */
export type ToolState = "running" | "done" | "failed" | "stopped";

/** One step an agent took with a tool, as the provider reported it. Raw output is never sent to the client, only its size. */
export interface ToolCallData {
  /** The provider's step identity, unique inside one run. */
  id: string;
  /** The tool's name. */
  name: string;
  /** A short description of the step. */
  summary: string;
  /** Where the step stands. */
  state: ToolState;
  /** Bytes of output the tool returned, when it returned any. */
  bytes?: number;
}

/** One piece of an agent's reply in the order it happened: written text, or a run of consecutive tool steps. */
export type ReplyPart = { kind: "text"; text: string } | { kind: "tools"; calls: ToolCallData[] };

/** An agent the composer can ask. */
export interface AgentOption {
  /** Stable id returned when picked. */
  id: string;
  /** The agent's name. */
  label: string;
  /** Its provider icon token. */
  icon?: string | null;
}

/** An agent that waits for the space Owner's approval before it can be asked, or before its change applies. */
export interface AgentReview {
  /** Stable id returned when picked. */
  id: string;
  /** The agent's name. */
  label: string;
  /** Why it waits, in a few words. */
  hint: string;
}
