import {DurableObject, WorkflowEntrypoint} from "cloudflare:workers";

const work = "/tmp/spectrums-preview";
const timeout = 18 * 60 * 1000;
const decoder = new TextDecoder();
const checkpointPath = "/tmp/spectrums-checkpoint.pgcustom";

async function exec(container, args, options) {
  const child = await container.exec(args, options);
  const {exitCode, stdout, stderr} = await child.output();
  if (exitCode !== 0) {
    throw new Error(`${args[0]} exited with ${exitCode}\n${decoder.decode(stdout).slice(-1800)}\n${decoder.decode(stderr).slice(-1800)}`);
  }
  return decoder.decode(stdout);
}

export class IngestPreviewContainer extends DurableObject {
  async downloadCheckpoint(container, prefix) {
    if (!/^bootstrap\/\d{4}-\d{2}-\d{2}$/.test(prefix)) throw new Error("Invalid checkpoint prefix");
    const manifest = await this.env.ARCHIVE_CHECKPOINTS.get(`${prefix}/manifest.json`);
    if (!manifest || manifest.size > 16384) throw new Error("Checkpoint manifest unavailable");
    const {format, postgres_major, sha256, parts} = await manifest.json();
    if (format !== "pgcustom" || postgres_major !== 19 || !/^[a-f0-9]{64}$/.test(sha256)
        || !Array.isArray(parts) || !parts.length || parts.length > 32) {
      throw new Error("Invalid checkpoint manifest");
    }
    for (const [index, part] of parts.entries()) {
      const name = `part-${String(index).padStart(3, "0")}`;
      if (part.name !== name || !Number.isInteger(part.bytes) || part.bytes < 1 || part.bytes > 64 * 1024 * 1024) {
        throw new Error("Invalid checkpoint part");
      }
      const object = await this.env.ARCHIVE_CHECKPOINTS.get(`${prefix}/${name}`);
      if (!object || object.size !== part.bytes) throw new Error(`Checkpoint part ${name} unavailable`);
      await exec(container, ["tee", "-a", checkpointPath], {stdin: object.body, stdout: "ignore"});
    }
    const digest = await exec(container, ["sha256sum", checkpointPath]);
    if (digest.split(/\s/, 1)[0] !== sha256) throw new Error("Checkpoint checksum mismatch");
  }

  async run(checkpoint) {
    const container = this.ctx.container;
    if (container.running) throw new Error("Preview container already running");
    const archive = await this.env.PREVIEW_SOURCE.fetch(new Request("https://assets.invalid/spectrums-src.tar.gz"));
    if (!archive.ok || !archive.body) throw new Error("Preview source bundle unavailable");

    await this.ctx.storage.setAlarm(Date.now() + timeout);
    try {
      container.start({
        image: "cloudflare/debian-trixie",
        entrypoint: ["sleep", "infinity"],
        instance: "standard-4",
        enableInternet: true,
      });
      await container.setInactivityTimeout(60_000);
      await exec(container, ["mkdir", "-p", work]);
      await exec(container, ["tar", "-xzf", "-", "-C", work], {stdin: archive.body});
      const command = ["sh", "scripts/container_preview.sh"];
      if (checkpoint) {
        await this.downloadCheckpoint(container, checkpoint);
        command.push(checkpointPath);
      }
      const output = await exec(container, command, {cwd: work});
      return {result: output.split("\n").filter(line => /^(house|senate|restored-rolls)\|/.test(line))};
    } finally {
      if (container.running) await container.destroy();
      await this.ctx.storage.deleteAlarm();
    }
  }

  async alarm() {
    if (this.ctx.container.running) await this.ctx.container.destroy();
  }
}

export class IngestPreview extends WorkflowEntrypoint {
  async run(event, step) {
    const checkpoint = event.payload?.checkpoint;
    const operation = checkpoint ? "verify archive checkpoint restore" : "compile and ingest two official rolls";
    return step.do(operation,
      {timeout: "20 minutes", retries: {limit: 0, delay: "30 seconds", backoff: "constant"}},
      () => this.env.INGEST_PREVIEW.getByName(event.instanceId).run(checkpoint));
  }
}

export default {fetch: () => new Response(null, {status: 404})};
