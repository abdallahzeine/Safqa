import type { CommandInput, Debt } from '../api/contracts';

/** The Move payment list shows this many debts at most. */
export const MOVE_CHOICES = 20;

/**
 * What the Move payment list asks for: the open debts, newest first, matching the name or phone
 * typed so far. It reads one more than it shows, so the debt the payment is leaving can be
 * dropped from the list and 20 are still left to show.
 */
export function moveRequest(search: string): CommandInput<'debts_list'> {
  const text = search.trim();
  return { status: 'open', ...(text === '' ? {} : { search: text }), limit: MOVE_CHOICES + 1 };
}

/**
 * The debts the payment can move to, from what `moveRequest` found: open ones only, never the debt
 * it is leaving, at most 20. The debt already chosen stays in the list when a later search no longer
 * finds it, so the choice cannot vanish from under the person; it takes the place of the last row.
 */
export function moveChoices(found: Debt[], leaving: number, chosen: Debt | null): Debt[] {
  const choices = found.filter((debt) => debt.id !== leaving && debt.status === 'open').slice(0, MOVE_CHOICES);
  if (chosen === null || chosen.id === leaving || chosen.status !== 'open') return choices;
  if (choices.some((debt) => debt.id === chosen.id)) return choices;
  return [chosen, ...choices.slice(0, MOVE_CHOICES - 1)];
}
