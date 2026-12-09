import { createRequire } from "node:module";
import path from "node:path";
import ftaBinaries from "../../bin/fta-binaries.json" with { type: "json" };

const binaryByPlatform: Record<string, string> = ftaBinaries;

function locateFtaCliDirectory(): string {
  try {
    return path.dirname(createRequire(import.meta.url).resolve("fta-cli/package.json"));
  } catch (error) {
    throw new Error(
      "fta-cli not found. Please install 'fta-cli' (peer dependency) in your project and re-run: npm i -D fta-cli",
      { cause: error },
    );
  }
}

export function resolveFtaBinary(): string {
  const binary = binaryByPlatform[`${process.platform}-${process.arch}`];
  if (binary === undefined) {
    throw new Error(`fta-cli ships no binary for ${process.platform}-${process.arch}`);
  }
  return path.join(locateFtaCliDirectory(), "binaries", binary);
}
