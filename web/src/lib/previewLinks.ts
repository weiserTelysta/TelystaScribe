// srcdoc inherits the application base URL. Never let a link navigate the frame.
export function previewLinks(english: boolean, chapter = -1) {
  return `
(function(){
  function jump(hash){
    var id = hash.slice(1);
    try { id = decodeURIComponent(id); } catch {}
    var target = document.getElementById(id);
    if (!target) {
      var notice = document.createElement("div");
      notice.setAttribute("role","status");
      notice.textContent = "${english ? "Link target unavailable in this preview" : "当前预览中没有此链接的目标"}";
      notice.style.cssText = "position:fixed;bottom:12px;left:12px;background:#173c30;color:white;padding:8px;writing-mode:horizontal-tb;z-index:100";
      document.body.appendChild(notice);
      setTimeout(function(){notice.remove()},2400);
      return;
    }
    target.scrollIntoView({block:"center",inline:"center"});
    target.animate([{backgroundColor:"#f9dc82"},{backgroundColor:"transparent"}],2200);
  }
  function follow(e){
    var link = e.target.closest && e.target.closest("a[href]");
    if(!link)return;
    e.preventDefault();
    e.stopImmediatePropagation();
    var href=link.getAttribute("href").trim();
    if(href.startsWith("#"))return jump(href);
    var m=href.match(/^(?:(?:[.]{1,2}|chapters)[/])*c([0-9]+)[.]xhtml(#.*)?$/);
    if(!m || ${chapter} < 0)return jump("");
    if(Number(m[1])===${chapter}) {
      if(m[2])jump(m[2]); else window.scrollTo(0,0);
      return;
    }
    window.parent.postMessage({type:"ts-chapter",index:Number(m[1]),hash:m[2]},"*");
  }
  document.addEventListener("click",follow,true);
  document.addEventListener("auxclick",follow,true);
  window.addEventListener("message",function(e){
    if(e.source===parent && e.data && e.data.type==="ts-anchor" && typeof e.data.hash==="string")jump(e.data.hash);
  });
})();
`;
}
