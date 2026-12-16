// @ts-check
const pathNode = document.getElementById("path");
const linesNode = document.getElementById("lines");

function render(snapshot) {
  if (pathNode) pathNode.textContent = snapshot.path || "";
  if (!linesNode) return;
  linesNode.textContent = "";
  for (const row of snapshot.lines || []) {
    const line = document.createElement("div");
    line.className = "row";
    if (row.line === null) {
      line.textContent = row.text;
    } else {
      const button = document.createElement("button");
      button.className = "kagan-button";
      button.type = "button";
      button.textContent = row.text;
      button.addEventListener("click", () => {
        window.kagan.post({ type: "comment", line: row.line, text: "Please explain this line." });
      });
      line.append(button);
    }
    linesNode.append(line);
  }
}

window.kagan.addEventListener("kagan", (event) => {
  if (event.detail && event.detail.lines) render(event.detail);
});
window.kagan.post({ type: "refresh" });
