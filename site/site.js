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
const shot = document.querySelector(".mainshot"),
  picture = shot.querySelector("img"),
  expand = document.querySelector(".expand");
const tabs = document.querySelectorAll(".switch button");
for (const btn of tabs)
  btn.onclick = () => {
    for (const tab of tabs)
      tab.setAttribute("aria-pressed", String(tab === btn));
    expand.href = shot.href = picture.src = btn.dataset.src;
    picture.alt = btn.dataset.text;
    shot.setAttribute(
      "aria-label",
      expand.textContent.trim() + " · " + picture.alt,
    );
    if (!matchMedia("(prefers-reduced-motion:reduce)").matches)
      picture.animate([{ opacity: 0.6 }, { opacity: 1 }], { duration: 230 });
  };
const modal = document.querySelector("dialog");
modal.querySelector("button").onclick = () => modal.close();
modal.onclick = (e) => {
  if (e.target === modal) modal.close();
};
for (const link of document.querySelectorAll(".shot,.expand"))
  link.onclick = (e) => {
    if (e.ctrlKey || e.metaKey || e.shiftKey || e.altKey || !modal.showModal)
      return;
    e.preventDefault();
    const img = modal.querySelector("img");
    img.src = modal.querySelector("a").href = link.href;
    img.alt = (link.querySelector("img") || picture).alt;
    modal.showModal();
  };
const toc = document.querySelectorAll("aside a");
const sections = Array.from(toc, (a) => document.querySelector(a.hash));
function syncSection() {
  let index = sections.findLastIndex(
    (s) => s.getBoundingClientRect().top < innerHeight * 0.35,
  );
  toc.forEach((a, i) => a.classList.toggle("active", i === Math.max(index, 0)));
}
addEventListener("scroll", syncSection, { passive: true });
syncSection();
