export const activeReleaseKey = "_release/active.json";
export const bootstrapRelease = "update-2026-12-22-702";
export const releaseId = /^update-[a-z0-9-]+$/;
export const directAsset = /^\/(?:archive\/(?:coverage\.json|members\.json|spectrum\/.+\.json)|data\/(?:topics\/presets\.json|history\/(?:house|senate)\/passage\/totals\.json)|maps\/(?:house|senate)\/passage\/\d+\/sign\.json)$/;

export async function activeRelease(bucket) {
  const object = await bucket.get(activeReleaseKey);
  if (!object) return null;
  const state = await object.json();
  if (!releaseId.test(state.release)) throw new Error("Invalid active release");
  return {...state, etag: object.etag};
}
