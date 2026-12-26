// Lists beside the text of the documentation fold up where there is no room for
// them. This runs before the page is drawn, so that nothing jumps.
for (const fold of document.querySelectorAll("[data-fold]")) {
  const narrow = matchMedia(fold.dataset.fold);
  const follow = () => {
    fold.open = !narrow.matches;
  };
  narrow.addEventListener("change", follow);
  follow();
}
