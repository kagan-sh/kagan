const line = document.getElementById("line");

window.addEventListener("kagan", (event) => {
  const detail = event.detail;
  line.textContent =
    detail && detail.from === "plugin"
      ? "plugin heard " + JSON.stringify(detail.echo)
      : JSON.stringify(detail);
});

document.getElementById("send").addEventListener("click", () => {
  window.kagan.post({ from: "page", text: document.getElementById("name").value });
});
