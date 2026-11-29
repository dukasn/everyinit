const dialog = document.querySelector<HTMLDialogElement>("#docs-version-dialog");
const openButton = document.querySelector<HTMLButtonElement>("#docs-version-open");
const closeButton = dialog?.querySelector<HTMLButtonElement>("[data-version-close]");

if (dialog && openButton) {
  openButton.addEventListener("click", () => dialog.showModal());
  closeButton?.addEventListener("click", () => dialog.close());
  dialog.addEventListener("click", (event) => {
    if (event.target === dialog) dialog.close();
  });
}
