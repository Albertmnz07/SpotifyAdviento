import type { ApiError, HealthResponse } from "./contracts/api.js";

type AppRoute = { kind: "creator" } | { kind: "visitor"; shareToken: string } | { kind: "home" };

function parseRoute(pathname: string): AppRoute {
  if (pathname === "/create" || pathname === "/create/") {
    return { kind: "creator" };
  }

  const shareMatch = /^\/c\/([^/]+)\/?$/.exec(pathname);
  const shareToken = shareMatch?.[1];
  if (shareToken) {
    return { kind: "visitor", shareToken };
  }

  return { kind: "home" };
}

function createElement<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className: string,
  textContent: string,
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  el.className = className;
  el.textContent = textContent;
  return el;
}

async function fetchHealthStatus(): Promise<string> {
  try {
    const response = await fetch("/api/health", {
      headers: { Accept: "application/json" },
    });

    if (response.ok) {
      const data = (await response.json()) as HealthResponse;
      return `API status: ${data.status}`;
    }

    const error = (await response.json()) as ApiError;
    return `API status: ${error.code}`;
  } catch {
    return "API status: unreachable";
  }
}

function renderShell(container: HTMLElement, route: AppRoute): void {
  const card = document.createElement("section");
  card.className = "shell-card";

  if (route.kind === "creator") {
    document.title = "Creator — Musical Advent Calendar";
    card.append(
      createElement("p", "shell-kicker", "Creator Workspace"),
      createElement("h1", "shell-title", "Create a Musical Advent Calendar"),
      createElement(
        "p",
        "shell-description",
        "Curate a contiguous 1–31 day countdown and publish a Share Link.",
      ),
    );
  } else if (route.kind === "visitor") {
    document.title = "Calendar — Musical Advent Calendar";
    card.append(
      createElement("p", "shell-kicker", "Visitor Share Link"),
      createElement("h1", "shell-title", "Musical Advent Calendar"),
      createElement(
        "p",
        "shell-description",
        `Opening calendar for share link ${route.shareToken}.`,
      ),
    );
  } else {
    document.title = "Musical Advent Calendar";
    card.append(
      createElement("p", "shell-kicker", "Musical Advent"),
      createElement("h1", "shell-title", "Share a Daily Musical Countdown"),
      createElement(
        "p",
        "shell-description",
        "Open a Creator workspace to curate and publish a new calendar.",
      ),
    );
    const link = createElement("a", "shell-link", "Go to Creator view (/create)");
    link.href = "/create";
    card.append(link);
  }

  const statusEl = createElement("p", "shell-meta", "Checking API status...");
  card.append(statusEl);

  container.replaceChildren(card);

  void fetchHealthStatus().then((statusText) => {
    statusEl.textContent = statusText;
  });
}

const appRoot = document.getElementById("app");
if (appRoot) {
  renderShell(appRoot, parseRoute(window.location.pathname));
}
