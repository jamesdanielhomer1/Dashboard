// The time that someone points at. Charts, numbers and the state timeline share it, so all of
// them show the same moment.

const hearing = new Set();
let waits = false;

export const cursor = {
  /** Server time in milliseconds, or null while nobody points at anything. */
  at: null,

  point(at) {
    if (at === this.at) return;
    this.at = at;
    if (waits) return;
    waits = true;
    // The pointer moves more often than the screen can show.
    requestAnimationFrame(() => {
      waits = false;
      for (const hear of hearing) {
        try {
          hear();
        } catch (error) {
          console.error("showing the time that is pointed at", error);
        }
      }
    });
  },

  /** Runs `hear` when it changes. Gives a function that ends that. */
  follow(hear) {
    hearing.add(hear);
    return () => hearing.delete(hear);
  },
};
