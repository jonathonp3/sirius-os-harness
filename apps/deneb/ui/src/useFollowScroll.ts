/**
 * Keep a scroll container pinned to the bottom while the agent writes.
 *
 * The previous approach re-ran an effect on every `items` change and pinned
 * for a few animation frames. That misses three cases:
 *
 *  - **Height changes that are not an `items` change.** Markdown finishing,
 *    a code block highlighting, an image decoding, or the work section
 *    collapsing all change the height after the effect has stopped pinning.
 *  - **A frame cancelled on every token.** The cleanup ran on each update, so
 *    a fast stream could cancel the pin before it ever scrolled.
 *  - **Following being switched off by our own scroll.** Setting `scrollTop`
 *    fires a scroll event; if it landed a frame late it read as the user
 *    scrolling away and turned following off mid-answer.
 *
 * A MutationObserver on the content fixes the first case, a single persistent
 * observer replaces the per-update frames, and a short grace window after a
 * programmatic scroll stops the third.
 */

import { useCallback, useEffect, useRef, useState } from "react";

/** How close to the bottom still counts as "following". */
const FOLLOW_THRESHOLD = 48;

/** Milliseconds to ignore scroll events caused by our own pinning. */
const SELF_SCROLL_GRACE = 120;

export interface FollowScroll {
  /** Attach to the scrolling element. */
  containerRef: React.RefObject<HTMLElement | null>;
  /** Attach to the element whose height changes as content arrives. */
  contentRef: React.RefObject<HTMLDivElement | null>;
  /** True while the view is following the bottom. */
  followingRef: React.RefObject<boolean>;
  /** The same flag as state, for rendering a "jump to latest" control. */
  following: boolean;
  /** Wire to the container's onScroll. */
  onScroll: () => void;
  /** Jump to the bottom and resume following. */
  scrollToBottom: () => void;
}

export function useFollowScroll(): FollowScroll {
  const containerRef = useRef<HTMLElement | null>(null);
  const contentRef = useRef<HTMLDivElement | null>(null);
  const followingRef = useRef(true);
  const [following, setFollowing] = useState(true);
  // Timestamp of the last scroll we caused ourselves.
  const selfScrollAt = useRef(0);
  // A pin scheduled for the next frame, so bursts collapse into one scroll.
  const pending = useRef(0);

  const pin = useCallback(() => {
    const element = containerRef.current;
    if (!element || !followingRef.current) return;
    selfScrollAt.current = Date.now();
    element.scrollTop = element.scrollHeight;
  }, []);

  const schedulePin = useCallback(() => {
    if (pending.current) return;
    pending.current = requestAnimationFrame(() => {
      pending.current = 0;
      pin();
    });
  }, [pin]);

  const onScroll = useCallback(() => {
    const element = containerRef.current;
    if (!element) return;
    // A scroll event within the grace window is almost certainly ours.
    if (Date.now() - selfScrollAt.current < SELF_SCROLL_GRACE) return;
    const distance = element.scrollHeight - element.scrollTop - element.clientHeight;
    const next = distance <= FOLLOW_THRESHOLD;
    followingRef.current = next;
    setFollowing(next);
  }, []);

  const scrollToBottom = useCallback(() => {
    followingRef.current = true;
    setFollowing(true);
    pin();
  }, [pin]);

  // Follow every content change, whatever caused it.
  //
  // A ResizeObserver on the wrapper is not enough: the wrapper is a flex child
  // whose height comes from the container's scroll content, and once it has
  // been measured the observer stops firing even as rows are appended. A
  // MutationObserver on the same subtree catches appended rows, streamed text,
  // and attribute changes such as a block expanding, which is what actually
  // moves the transcript.
  useEffect(() => {
    const content = contentRef.current;
    if (!content || typeof MutationObserver === "undefined") return;
    const observer = new MutationObserver(() => schedulePin());
    observer.observe(content, {
      childList: true,
      subtree: true,
      characterData: true,
      attributes: true,
    });
    return () => observer.disconnect();
  }, [schedulePin]);

  // A window resize changes how much is visible, so re-pin for that too.
  useEffect(() => {
    const onResize = () => schedulePin();
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, [schedulePin]);

  // Pin once on mount so a restored transcript opens at the bottom.
  useEffect(() => {
    schedulePin();
    return () => {
      if (pending.current) cancelAnimationFrame(pending.current);
      pending.current = 0;
    };
  }, [schedulePin]);

  return { containerRef, contentRef, followingRef, following, onScroll, scrollToBottom };
}
