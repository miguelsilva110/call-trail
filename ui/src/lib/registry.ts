/** Lets the `c` key open the comment box of whichever change box is current. */
const openers = new Map<string, () => void>();

export function registerOpener(changeId: string, open: () => void): () => void {
  openers.set(changeId, open);
  return () => {
    if (openers.get(changeId) === open) openers.delete(changeId);
  };
}

export function openComment(changeId: string | null) {
  if (changeId) openers.get(changeId)?.();
}
