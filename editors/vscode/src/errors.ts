// Parsing of `ow check` output. Pure code (no vscode import) so it can be
// unit tested with node:test.
//
// The runner reports one error per checked file in this shape:
//
//   ow: /path/to/app.ow: line 3, column 5: unknown name `x`
//       3 | print x
//         |     ^
//
// An error inside an imported module names that module's file instead of
// the entry file. Column is omitted when the error has no column:
// `path: line 3: message`. Success prints `OK path` per file.

export interface OwProblem {
  /** File the error belongs to, exactly as printed by ow. */
  file: string;
  /** 1-based line, as printed by ow. */
  line: number;
  /** 1-based column, or 0 when ow printed none. */
  column: number;
  message: string;
}

const PROBLEM = /^(?:ow: )?(.+?): line (\d+)(?:, column (\d+))?: (.+)$/;

export function parseOwCheckOutput(output: string): OwProblem[] {
  const problems: OwProblem[] = [];
  for (const rawLine of output.split(/\r?\n/)) {
    const line = rawLine.trimEnd();
    if (line.startsWith("OK ")) {
      continue;
    }
    const match = PROBLEM.exec(line);
    if (match) {
      problems.push({
        file: match[1],
        line: Number(match[2]),
        column: match[3] ? Number(match[3]) : 0,
        message: match[4],
      });
    }
  }
  return problems;
}

/** True when the output carries a problem ow could not place on a line. */
export function hasUnplacedError(output: string, exitCode: number): boolean {
  if (exitCode === 0) {
    return false;
  }
  if (parseOwCheckOutput(output).length > 0) {
    return false;
  }
  return output.trim().length > 0;
}
