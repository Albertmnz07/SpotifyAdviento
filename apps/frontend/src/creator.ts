import type {
  ApiError,
  CreatorSessionLoginRequest,
  CreatorSessionResponse,
} from "./contracts/api.js";
import { createElement } from "./dom.js";
import { createTrackSearch } from "./track-search.js";

async function fetchSessionStatus(): Promise<boolean> {
  const response = await fetch("/api/creator/session", {
    method: "GET",
    credentials: "same-origin",
    headers: { Accept: "application/json" },
  });

  if (!response.ok) {
    throw new Error(`Session check failed with status ${response.status}`);
  }

  const data = (await response.json()) as CreatorSessionResponse;
  return data.authenticated;
}

type LoginResult = { ok: true } | { ok: false; message: string };

async function submitLogin(secret: string): Promise<LoginResult> {
  const payload: CreatorSessionLoginRequest = { secret };
  try {
    const response = await fetch("/api/creator/session", {
      method: "POST",
      credentials: "same-origin",
      headers: {
        "Content-Type": "application/json",
        Accept: "application/json",
      },
      body: JSON.stringify(payload),
    });

    if (response.ok) {
      return { ok: true };
    }

    let apiError: ApiError | null = null;
    try {
      apiError = (await response.json()) as ApiError;
    } catch {
      apiError = null;
    }

    if (response.status === 401 || apiError?.code === "UNAUTHORIZED") {
      return {
        ok: false,
        message: "Invalid access secret. Please check the secret and try again.",
      };
    }

    if (response.status === 429 || apiError?.code === "RATE_LIMITED") {
      const retryAfter = response.headers.get("Retry-After");
      const retrySuffix = retryAfter ? ` Try again in ${retryAfter}s.` : " Please wait a moment.";
      return {
        ok: false,
        message: `Too many failed attempts.${retrySuffix}`,
      };
    }

    if (response.status === 400 || apiError?.code === "INVALID_REQUEST") {
      return {
        ok: false,
        message: "Please enter a non-empty access secret.",
      };
    }

    return {
      ok: false,
      message: apiError?.message ?? "Unable to sign in right now. Please try again.",
    };
  } catch {
    return {
      ok: false,
      message: "Could not reach the server. Please check your connection and try again.",
    };
  }
}

async function submitLogout(): Promise<boolean> {
  try {
    const response = await fetch("/api/creator/session", {
      method: "DELETE",
      credentials: "same-origin",
    });
    return response.ok || response.status === 204;
  } catch {
    return false;
  }
}

function renderLoading(container: HTMLElement): void {
  const card = createElement("section", "shell-card");
  card.append(
    createElement("p", "shell-kicker", "Creator Workspace"),
    createElement("h1", "shell-title", "Checking Creator session..."),
    createElement("p", "shell-description", "Verifying your current session status."),
  );
  container.replaceChildren(card);
}

function renderLoginPrompt(container: HTMLElement, initialNotice?: string): void {
  const card = createElement("section", "shell-card");
  card.append(
    createElement("p", "shell-kicker", "Creator Workspace"),
    createElement("h1", "shell-title", "Sign in as Creator"),
    createElement(
      "p",
      "shell-description",
      "Enter the configured access secret to curate a Calendar and publish a Share Link.",
    ),
  );

  const form = createElement("form", "auth-form");
  form.noValidate = true;

  const field = createElement("div", "auth-field");
  const label = createElement("label", "auth-label", "Access secret");
  label.htmlFor = "creator-secret";

  const input = createElement("input", "auth-input");
  input.id = "creator-secret";
  input.name = "secret";
  input.type = "password";
  input.autocomplete = "current-password";
  input.placeholder = "Enter access secret";
  input.required = true;

  field.append(label, input);

  const feedback = createElement("p", "auth-error");
  feedback.setAttribute("role", "alert");
  feedback.setAttribute("aria-live", "polite");
  if (initialNotice) {
    feedback.textContent = initialNotice;
    feedback.hidden = false;
  } else {
    feedback.hidden = true;
  }

  const submitButton = createElement("button", "btn-primary", "Unlock Workspace");
  submitButton.type = "submit";

  form.append(field, feedback, submitButton);
  card.append(form);
  container.replaceChildren(card);

  input.focus();

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    const secret = input.value;
    if (!secret) {
      feedback.textContent = "Please enter your access secret.";
      feedback.hidden = false;
      input.focus();
      return;
    }

    feedback.hidden = true;
    feedback.textContent = "";
    submitButton.disabled = true;
    submitButton.textContent = "Signing in...";

    void submitLogin(secret).then((result) => {
      if (result.ok) {
        renderAuthenticatedWorkspace(container);
        return;
      }

      submitButton.disabled = false;
      submitButton.textContent = "Unlock Workspace";
      feedback.textContent = result.message;
      feedback.hidden = false;
      input.value = "";
      input.focus();
    });
  });
}

function renderAuthenticatedWorkspace(container: HTMLElement): void {
  const card = createElement("section", "shell-card");

  const headerRow = createElement("div", "workspace-header");
  const headingGroup = createElement("div", "workspace-heading");
  headingGroup.append(
    createElement("p", "shell-kicker", "Creator Workspace"),
    createElement("h1", "shell-title", "Create a Musical Advent Calendar"),
  );

  const logoutButton = createElement("button", "btn-secondary", "Log out");
  logoutButton.type = "button";
  headerRow.append(headingGroup, logoutButton);

  const description = createElement(
    "p",
    "shell-description",
    "You are signed in as Creator. Curate a contiguous 1–31 day Calendar and publish a Share Link.",
  );

  const statusNote = createElement(
    "p",
    "shell-meta",
    "Session active (7-day HTTP-only cookie). Reloading this page keeps you signed in.",
  );

  const errorBanner = createElement("p", "auth-error");
  errorBanner.setAttribute("role", "alert");
  errorBanner.hidden = true;

  const trackSearch = createTrackSearch(() => {
    renderLoginPrompt(container, "Your Creator session expired. Please sign in again.");
  });

  card.append(headerRow, description, trackSearch.element, errorBanner, statusNote);
  container.replaceChildren(card);

  logoutButton.addEventListener("click", () => {
    logoutButton.disabled = true;
    logoutButton.textContent = "Logging out...";
    errorBanner.hidden = true;

    void submitLogout().then((ok) => {
      if (ok) {
        renderLoginPrompt(container);
        return;
      }

      logoutButton.disabled = false;
      logoutButton.textContent = "Log out";
      errorBanner.textContent = "Could not log out right now. Please try again.";
      errorBanner.hidden = false;
    });
  });
}

export function mountCreatorView(container: HTMLElement): void {
  document.title = "Creator — Musical Advent Calendar";
  renderLoading(container);

  void fetchSessionStatus()
    .then((authenticated) => {
      if (authenticated) {
        renderAuthenticatedWorkspace(container);
      } else {
        renderLoginPrompt(container);
      }
    })
    .catch(() => {
      renderLoginPrompt(
        container,
        "Could not verify session status. Enter your access secret to sign in.",
      );
    });
}
