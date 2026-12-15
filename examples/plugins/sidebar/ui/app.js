const list = document.getElementById("list");

function render(data) {
  list.className = "";
  list.replaceChildren();
  for (const project of data.projects || []) {
    const heading = document.createElement("div");
    heading.className = "project";
    heading.textContent = project.name;
    list.append(heading);
    for (const thread of (data.threads || []).filter((item) => item.projectId === project.id)) {
      const row = document.createElement("button");
      row.type = "button";
      row.id = `plain-list-${thread.id}`;
      row.className = "kagan-button thread" + (thread.shown ? " selected" : "");
      row.textContent = `${thread.unread ? "• " : ""}${thread.title} (${thread.status})`;
      row.title = row.textContent;
      row.addEventListener("click", () => window.kagan.post({ type: "open", threadId: thread.id }));
      list.append(row);
    }
  }
}

window.addEventListener("kagan", (event) => {
  if (event.detail && event.detail.threads) render(event.detail);
});

window.kagan.post({ type: "ready" });
