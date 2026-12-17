// "Bring things over": shown only when the computer has the importer. The
// import itself is not started from here (the shell has no call for it);
// this screen says where it is and moves on.
export const BRING_OVER_TITLE = "Bring things over";

export function BringOver() {
  return (
    <p class="body" data-part="bring-over-note">
      You can bring your files and settings from another drive or a Windows bundle into your home folder. Nothing is copied
      until you start it, and you can do it after setup.
    </p>
  );
}
