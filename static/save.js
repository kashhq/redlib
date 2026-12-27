// static/save.js
// Saves and unsaves without reloading the page. The buttons are plain forms (the save_form macro in
// utils.html) and still work without this script: the server then redirects back to the page.
// Leaving `redirect` out asks the server for an empty 204 instead (post.rs).
document.addEventListener("submit", async (e) => {
  const form = e.target.closest(".save_form");
  if (!form) return;
  e.preventDefault();
  if (form.dataset.busy) return;
  form.dataset.busy = "1";

  const saving = form.getAttribute("action") === "/save";
  const body = new URLSearchParams(new FormData(form));
  body.delete("redirect");
  const button = form.querySelector("button");
  try {
    // 204 only: a login page in front of the instance answers 200 and saves nothing
    const { status } = await fetch(form.action, { method: "POST", body });
    if (status !== 204) throw new Error(`HTTP ${status}`);
    form.setAttribute("action", saving ? "/unsave" : "/save");
    button.textContent = saving ? "unsave" : "save";
  } catch (error) {
    console.error("save failed:", error);
    button.textContent = saving ? "not saved, retry" : "still saved, retry";
  } finally {
    delete form.dataset.busy;
  }
});
