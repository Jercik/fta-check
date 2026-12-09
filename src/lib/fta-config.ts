import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import defaultConfig from "../../bin/fta-defaults.json" with { type: "json" };

/**
 * FTA configuration schema matching fta.json format.
 * All keys are optional - missing keys use FTA's built-in defaults.
 */
interface FtaConfig {
  output_limit?: number;
  score_cap?: number;
  include_comments?: boolean;
  exclude_under?: number;
  exclude_directories?: string[];
  exclude_filenames?: string[];
  extensions?: string[];
}

function findNearestConfigFile(directory: string): string | undefined {
  const candidate = path.join(directory, "fta.json");
  if (existsSync(candidate)) {
    return candidate;
  }
  const parent = path.dirname(directory);
  return parent === directory ? undefined : findNearestConfigFile(parent);
}

function readConfigFile(configPath: string): FtaConfig {
  try {
    const content = readFileSync(configPath, "utf8");
    const config: unknown = JSON.parse(content);
    if (config === null || typeof config !== "object" || Array.isArray(config)) {
      throw new TypeError(`Expected a JSON object in ${configPath}`);
    }
    return config;
  } catch (error) {
    if (error instanceof SyntaxError) {
      throw new SyntaxError(`Invalid JSON in ${configPath}: ${error.message}`, {
        cause: error,
      });
    }
    throw error;
  }
}

export function withTemporaryConfigFile<T>(config: FtaConfig, use: (configPath: string) => T): T {
  const temporaryDirectory = mkdtempSync(path.join(tmpdir(), "fta-check-"));
  try {
    const configPath = path.join(temporaryDirectory, "fta.json");
    writeFileSync(configPath, JSON.stringify(config, undefined, 2));
    return use(configPath);
  } finally {
    rmSync(temporaryDirectory, { recursive: true, force: true });
  }
}

export function loadConfig(directory: string, configFile: string | undefined): FtaConfig {
  const configPath = configFile ?? findNearestConfigFile(path.resolve(directory));
  const repoConfig = configPath === undefined ? undefined : readConfigFile(configPath);
  return { ...defaultConfig, ...repoConfig };
}
