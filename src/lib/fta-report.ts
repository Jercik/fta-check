import { readFileSync } from "node:fs";
import type { FtaResult } from "../fta-types.js";

function formatViolation(result: FtaResult): string {
  const h = result.halstead;

  return `
X ${result.file_name}
   FTA Score: ${result.fta_score.toFixed(2)} (${result.assessment})
   Lines: ${result.line_count.toString()} | Cyclomatic Complexity: ${result.cyclo.toString()}

   Halstead Metrics:
   - Unique operators: ${h.uniq_operators.toString()} | Unique operands: ${h.uniq_operands.toString()}
   - Total operators: ${h.total_operators.toString()} | Total operands: ${h.total_operands.toString()}
   - Volume: ${h.volume.toFixed(2)} | Difficulty: ${h.difficulty.toFixed(2)}
   - Estimated bugs: ${h.bugs.toFixed(2)}
`.trim();
}

export function printReport(violations: FtaResult[], threshold: number): void {
  console.error(`\nFTA Score Violations (threshold: ${threshold.toString()})\n`);

  for (const violation of violations) {
    console.error(`${formatViolation(violation)}\n`);
  }

  console.error(
    readFileSync(new URL("../../bin/refactoring-guidance.txt", import.meta.url), "utf8"),
  );
  console.error(
    `Found ${violations.length.toString()} file(s) exceeding threshold of ${threshold.toString()}`,
  );
}
