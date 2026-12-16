// @ts-check
const rowsNode = document.getElementById("rows");

function render(data) {
  if (!rowsNode) return;
  rowsNode.replaceChildren();
  for (const row of data.rows || []) {
    const item = document.createElement("div");
    item.textContent = row.type === "message" ? row.data?.text || "" : row.type;
    rowsNode.append(item);
  }
  if ((data.asked || []).length > 0) {
    const waiting = document.createElement("div");
    waiting.className = "kagan-status";
    waiting.dataset.status = "pending";
    waiting.textContent = "Waiting on you";
    rowsNode.append(waiting);
  }
}

async function load() {
  if (!rowsNode) return;
  try {
    render(await window.kagan.request({ type: "items" }));
  } catch (error) {
    rowsNode.textContent = String(error);
  }
}

window.kagan.addEventListener("kagan", (event) => {
  if (event.detail && (event.detail.rows || event.detail.asked)) render(event.detail);
});
load();
