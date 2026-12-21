import type { OperationToken } from "./operation-model";

export type OperationOutcome = { ok: boolean; message: string };

type OutcomeTarget = {
  complete: (token: OperationToken, message: string) => boolean;
  fail: (token: OperationToken, message: string) => boolean;
};

/**
 * The one feedback path for Organizer and Settings save/run actions: the
 * outcome settles the operation (shown by the shell's OperationStatusPanel)
 * and the same message goes to every other sink (shell status line, inline
 * route status). A null token means the operation never started, so only the
 * sinks hear about it.
 */
export function reportOperationOutcome(
  operations: OutcomeTarget,
  token: OperationToken | null,
  outcome: OperationOutcome,
  sinks: ReadonlyArray<(message: string) => void>,
): void {
  if (token !== null) {
    if (outcome.ok) operations.complete(token, outcome.message);
    else operations.fail(token, outcome.message);
  }
  for (const sink of sinks) sink(outcome.message);
}
