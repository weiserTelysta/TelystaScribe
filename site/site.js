const currentLang = document.documentElement.lang === "en" ? "en" : "zh";
const url = new URL(location.href);
const old = url.searchParams.get("lang");
if (old === "zh" || old === "en") {
  url.searchParams.delete("lang");
  if (old !== currentLang)
    url.pathname = new URL(
      document.querySelector(
        '.lang-opt[lang="' + (old === "zh" ? "zh-CN" : "en") + '"]',
      ).href,
    ).pathname;
  location.replace(url.href);
}
for (const link of document.querySelectorAll(".lang-opt")) {
  link.addEventListener("click", () => {
    link.hash = location.hash;
  });
}
const $ = (s) => document.querySelector(s),
  demo = $(".window"),
  poem = $(".poem"),
  statusLine = $(".decision span"),
  initial = statusLine.innerHTML;
const motion = matchMedia("(prefers-reduced-motion: reduce)");
function scan() {
  demo.classList.remove("scanning");
  void demo.offsetWidth;
  demo.classList.add("scanning");
}
new IntersectionObserver(([entry], observer) => {
  if (entry.isIntersecting) {
    scan();
    observer.disconnect();
  }
}).observe(demo);
$("#replay").onclick = () => {
  review("");
  scan();
};
function review(state) {
  for (const btn of poem.querySelectorAll("button")) btn.disabled = !!state;
  poem.classList.toggle("accepted", state === "accepted");
  poem.classList.toggle("kept", state === "kept");
  $("#keep").hidden = $("#accept").hidden = !!state;
  $("#undo").hidden = !state;
  const zh = currentLang === "zh";
  if (!state) statusLine.innerHTML = initial;
  else
    statusLine.textContent =
      state === "accepted"
        ? zh
          ? "已采纳「弦」"
          : "Accepted 弦"
        : zh
          ? "已保留「絃」"
          : "Kept 絃";
  if (!motion.matches)
    poem
      .querySelector(state === "kept" ? "del" : "ins")
      .animate(
        [{ boxShadow: "0 0 0 5px #00a97b44" }, { boxShadow: "none" }],
        600,
      );
}
$("#keep").onclick = () => review("kept");
$("#accept").onclick = () => review("accepted");
$("#undo").onclick = () => review("");
for (const btn of document.querySelectorAll("[data-dir]"))
  btn.onclick = () => {
    for (const item of document.querySelectorAll("[data-dir]"))
      item.setAttribute("aria-pressed", String(item === btn));
    poem.classList.toggle("vertical", btn.dataset.dir === "v");
    if (!motion.matches)
      poem.animate(
        [
          { opacity: 0.25, transform: "translateY(6px)" },
          { opacity: 1, transform: "none" },
        ],
        320,
      );
  };

$("del button").onclick = () => review("kept");
$("ins button").onclick = () => review("accepted");
