// Out-of-tree Bombadil LTL spec for dev.kagan.kanban's web panels (ui/board.html, ui/list.html).
// It runs against a served fixture of the plugin UI; it is not built into kagan or its Cargo workspace.
import { always, eventually, now, type Formula } from "@antithesishq/bombadil";
import {
  actions,
  extract,
  registerCustomAction,
  weighted,
  type ActionGenerator,
  type ActionTemplate,
  type State,
} from "@antithesishq/bombadil/browser";
import {
  clicks,
  inputs,
  navigation,
  scroll,
  waitOnce,
} from "@antithesishq/bombadil/browser/defaults/actions";

export {
  noConsoleErrors,
  noHttpErrorCodes,
  noUncaughtExceptions,
  noUnhandledPromiseRejections,
} from "@antithesishq/bombadil/browser/defaults/properties";

type ConsoleView = {
  exceptions: string[];
  errors: string[];
};

function argText(args: unknown[]): string {
  return args
    .map((arg) => (typeof arg === "string" ? arg : JSON.stringify(arg)))
    .join(" ");
}

const consoleView = extract((state: State): ConsoleView => ({
  exceptions: state.errors.uncaughtExceptions.map((entry) => entry.text),
  errors: state.console
    .filter((entry) => entry.level === "error")
    .map((entry) => argText(entry.args)),
}));

// Contract: plugin pages must not throw uncaught exceptions or log console errors during use.
export const noUncaughtConsoleErrors: Formula = always(
  () =>
    consoleView.current.exceptions.length === 0 &&
    consoleView.current.errors.length === 0,
);

type ColumnView = {
  stage: string;
  badge: number | null;
  wipWarning: boolean;
  cards: number;
  hidden: number;
};

// The board renders a column's ticket count as the number in .column-heading .tiny.
// An over-limit in-progress column instead shows "count / limit", so it is not a plain badge count.
const columnView = extract((state: State): ColumnView[] => {
  const columns = Array.from(
    state.document.querySelectorAll(".column[data-column]"),
  );
  return columns.map((column) => {
    const badgeText =
      column.querySelector(".column-heading .tiny")?.textContent?.trim() ?? "";
    let badge: number | null = 0;
    let wipWarning = false;
    if (badgeText !== "") {
      if (/^\d+$/.test(badgeText)) {
        badge = Number(badgeText);
      } else if (/^\d+\s*\/\s*\d+$/.test(badgeText)) {
        badge = Number(badgeText.split("/")[0]!.trim());
        wipWarning = true;
      } else {
        badge = null;
      }
    }
    const cards = column.querySelectorAll(".column-body .ticket-card").length;
    const moreText =
      column.querySelector(".column-footer .kagan-button")?.textContent?.trim() ??
      "";
    const hiddenMatch = /(\d+)\s+more/.exec(moreText);
    const hidden = hiddenMatch ? Number(hiddenMatch[1]) : 0;
    return {
      stage: column.getAttribute("data-column") ?? "",
      badge,
      wipWarning,
      cards,
      hidden,
    };
  });
});

// Contract: each board column's badge count matches its rendered cards (plus a "Show N more" footer).
export const columnBadgesMatchCards: Formula = always(() =>
  columnView.current.every(
    (column) =>
      column.badge === null ||
      column.wipWarning ||
      column.badge === column.cards + column.hidden,
  ),
);

const dialogView = extract((state: State) => ({
  dialogs: state.document.querySelectorAll(".dialog, [role='dialog']").length,
  backdrops: state.document.querySelectorAll(".dialog-backdrop").length,
}));

// Contract: the ticket detail dialog is either closed or open once, never stacked twice.
export const noDuplicateOpenDialogs: Formula = always(
  () =>
    dialogView.current.dialogs <= 1 &&
    dialogView.current.backdrops <= 1 &&
    (dialogView.current.dialogs === 0) === (dialogView.current.backdrops === 0),
);

const submittedTicket = extract(
  (state: State) =>
    state.document.documentElement?.getAttribute(
      "data-bombadil-submitted-ticket",
    ) ?? "",
);

const backlogTickets = extract((state: State) =>
  Array.from(
    state.document.querySelectorAll(
      '.column[data-column="backlog"] .column-body .ticket-card .card-title',
    ),
  ).map((node) => node.textContent?.trim() ?? ""),
);

// Contract: a ticket submitted through the Backlog composer renders in the Backlog column.
export const submittedTicketRendersInBacklog: Formula = always(() => {
  const title = submittedTicket.current;
  return now(() => title !== "").implies(
    eventually(() => backlogTickets.current.includes(title)).within(10, "seconds"),
  );
});

// The board composer needs an actual Enter keydown after its input event; the kit's generated
// inputs cannot press Enter, so this custom action is the only fixed multi-step trigger.
const submitTicket = registerCustomAction(
  "submitTicket",
  async (document, win, title: string) => {
    let composer = document.querySelector<HTMLInputElement>(
      "#new-ticket-composer",
    );
    if (!composer) {
      const open = document.querySelector<HTMLButtonElement>("#new-ticket");
      if (!open) throw new Error("New ticket control not found");
      open.click();
      composer = document.querySelector<HTMLInputElement>(
        "#new-ticket-composer",
      );
    }
    if (!composer) throw new Error("New ticket composer not found");
    const unique = `${title} ${Date.now()}-${Math.floor(Math.random() * 100000)}`;
    composer.focus();
    composer.value = unique;
    composer.dispatchEvent(new Event("input", { bubbles: true }));
    document.documentElement.setAttribute(
      "data-bombadil-submitted-ticket",
      unique,
    );
    composer.dispatchEvent(
      new KeyboardEvent("keydown", {
        key: "Enter",
        code: "Enter",
        bubbles: true,
        cancelable: true,
      }),
    );
    win.setTimeout(() => {
      if (
        document.documentElement.getAttribute(
          "data-bombadil-submitted-ticket",
        ) === unique
      ) {
        document.documentElement.removeAttribute(
          "data-bombadil-submitted-ticket",
        );
      }
    }, 15000);
  },
);

const canSubmitTicket = extract(
  (state: State) =>
    state.document.querySelector("#new-ticket, #new-ticket-composer") !== null,
);

const submitTicketAction: ActionGenerator<ActionTemplate> = actions(() => {
  if (!canSubmitTicket.current) return [];
  return [submitTicket("Bombadil ticket")];
});

export const kanbanActions: ActionGenerator<ActionTemplate> = weighted([
  [100, clicks],
  [100, inputs],
  [50, scroll],
  [10, navigation],
  [1, waitOnce],
  [30, submitTicketAction],
]);
