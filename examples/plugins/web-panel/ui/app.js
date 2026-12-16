const line = document.getElementById("line");

window.addEventListener("kagan", (event) => {
  const detail = event.detail;
  line.textContent =
    detail && detail.from === "plugin"
      ? "plugin heard " + JSON.stringify(detail.echo)
      : JSON.stringify(detail);
});

function paint() {
  const bg = getComputedStyle(document.documentElement)
    .getPropertyValue("--bg")
    .trim();
  document.body.dataset.bg = bg;
  const shown = document.getElementById("bg");
  if (shown) shown.textContent = bg;
  if (window.kagan && bg) window.kagan.post({ bg });
}

const theme = document.getElementById("kagan-theme");
if (theme) theme.addEventListener("load", paint);
paint();

window.kagan.post({ from: "page", text: "hello" });
window.kagan.request({ from: "page", ask: "echo" }).then(
  (value) => {
    const reply = document.getElementById("reply");
    if (reply) reply.textContent = "reply: " + JSON.stringify(value);
  },
  (error) => {
    const reply = document.getElementById("reply");
    if (reply) reply.textContent = "error: " + String(error);
  },
);

const menu = document.getElementById("menu");
const toggle = document.getElementById("menu-toggle");
if (toggle && menu) {
  toggle.addEventListener("click", () => {
    menu.hidden = !menu.hidden;
  });
}

const send = document.getElementById("send");
if (send) send.addEventListener("click", () => window.kagan.post({ from: "page", text: "again" }));
