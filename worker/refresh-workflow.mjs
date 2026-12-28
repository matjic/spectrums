import {WorkflowEntrypoint} from "cloudflare:workers";
import {runRefresh} from "./refresh-run.mjs";
export {ReleaseContainer, ReleaseGateway} from "./release-container.mjs";

export default {
  fetch: () => new Response(null, {status: 404}),
  async scheduled(event, env) {
    await env.SPECTRUMS_REFRESH.create({id: `coverage-${event.scheduledTime}`});
  },
};

export class SpectrumsRefresh extends WorkflowEntrypoint {
  run(event, step) {
    return runRefresh(event, step, this.env);
  }
}
