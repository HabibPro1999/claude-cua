// Top-level `const`, `let`, and `class` declarations become `var`, so a later js call
// can declare the same name again. Only statements directly in the program body
// change; declarations inside blocks, loops, and functions keep their scope.

import { parse } from "acorn";

/** @param {string} code */
export function redeclarable(code) {
  let program;
  try {
    program = parse(code, { ecmaVersion: "latest", sourceType: "script", allowAwaitOutsideFunction: true, allowReturnOutsideFunction: true, allowHashBang: true });
  } catch {
    return code; // the REPL reports the syntax error
  }
  const edits = [];
  for (const node of program.body) {
    if (node.type === "VariableDeclaration" && (node.kind === "const" || node.kind === "let")) {
      edits.push([node.start, node.start + node.kind.length, "var"]);
    } else if (node.type === "ClassDeclaration" && node.id) {
      edits.push([node.start, node.start, `var ${node.id.name} = `], [node.end, node.end, ";"]);
    }
  }
  let out = code;
  for (const [start, end, text] of edits.reverse()) out = out.slice(0, start) + text + out.slice(end);
  return out;
}
