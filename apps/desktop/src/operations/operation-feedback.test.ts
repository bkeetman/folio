import { deepEqual } from "node:assert/strict";
import { test } from "node:test";

import { reportOperationOutcome } from "./operation-feedback";
import { createOperationModel } from "./operation-model";

test("a success settles the operation and every sink with the same message", () => {
  const model = createOperationModel(() => 0);
  const token = model.begin("metadata", { label: "Cleaning descriptions", canCancel: false });
  const heard: string[] = [];
  reportOperationOutcome(model, token, { ok: true, message: "Updated descriptions for 3 books." }, [
    (message) => heard.push(`status:${message}`),
    (message) => heard.push(`inline:${message}`),
  ]);
  const snapshot = model.getSnapshot();
  deepEqual(
    { status: snapshot.status, message: "message" in snapshot ? snapshot.message : null },
    { status: "success", message: "Updated descriptions for 3 books." },
  );
  deepEqual(heard, [
    "status:Updated descriptions for 3 books.",
    "inline:Updated descriptions for 3 books.",
  ]);
});

test("a failure marks the operation failed with the user-facing message", () => {
  const model = createOperationModel(() => 0);
  const token = model.begin("organize", { label: "Preparing organize plan", canCancel: false });
  const heard: string[] = [];
  reportOperationOutcome(
    model,
    token,
    { ok: false, message: "Could not prepare organize plan: denied" },
    [(message) => heard.push(message)],
  );
  const snapshot = model.getSnapshot();
  deepEqual(
    { status: snapshot.status, message: "message" in snapshot ? snapshot.message : null },
    { status: "error", message: "Could not prepare organize plan: denied" },
  );
  deepEqual(heard, ["Could not prepare organize plan: denied"]);
});

test("without a started operation only the sinks are told", () => {
  const model = createOperationModel(() => 0);
  const heard: string[] = [];
  reportOperationOutcome(model, null, { ok: false, message: "Could not prepare organize plan: x" }, [
    (message) => heard.push(message),
  ]);
  deepEqual(model.getSnapshot().status, "idle");
  deepEqual(heard, ["Could not prepare organize plan: x"]);
});
