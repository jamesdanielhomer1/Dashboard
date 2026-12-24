// Talks to the server. Every failure becomes an ApiError with plain words and a hint.

export class ApiError extends Error {
  constructor(status, body) {
    super(body.error ?? "Something went wrong.");
    this.status = status;
    this.hint = body.hint ?? "";
    this.wait = body.wait ?? 0;
    /** The whole answer, for errors that carry more. */
    this.body = body;
  }
}

/** How long to wait for a script, which may take a minute by itself. */
export const SCRIPT_PATIENCE = 75_000;

/** Called when the server says that nobody is signed in. */
let signedOut = () => {};
export function onSignedOut(action) {
  signedOut = action;
}

export async function api(method, path, body, patience = 25_000) {
  let response;
  try {
    response = await fetch(`/api/${path}`, {
      method,
      headers: body ? { "Content-Type": "application/json" } : {},
      body: body ? JSON.stringify(body) : undefined,
      signal: AbortSignal.timeout(patience),
    });
  } catch {
    throw new ApiError(0, { error: "The server did not answer.", hint: "Check the connection, then try again." });
  }
  const answer = await response.json().catch(() => ({}));
  if (!response.ok || !answer.ok) {
    if (response.status === 401 && path !== "login") signedOut();
    throw new ApiError(response.status, answer);
  }
  return answer;
}
