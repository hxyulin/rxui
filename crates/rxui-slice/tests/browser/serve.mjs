// Builds the examples for a browser and serves them until it is stopped.
import { build, serve } from "./build.mjs";

const { origin } = await serve(build({ release: true }), Number(process.argv[2] ?? 0));
for (const page of ["web_dashboard.html", "web_dashboard.html?controls", "web_hud.html"]) {
  console.log(`${origin}/${page}`);
}
