// Outside text (notification bodies, window titles, Wi-Fi names…) goes into
// the page as text nodes only. These rules ban every way of handing a string
// to the HTML parser; lint-fixtures/banned.tsx lists what must be flagged
// (checked by scripts/lint-check.mjs).
import tseslint from "typescript-eslint";

const markupProps = ["innerHTML", "outerHTML", "insertAdjacentHTML", "setHTMLUnsafe", "createContextualFragment"];
const markupRe = `/^(${markupProps.join("|")})$/`;
// As JSX attributes or props objects (dangerouslySetInnerHTML is Preact's own).
const jsxRe = `/^(${[...markupProps, "dangerouslySetInnerHTML"].join("|")})$/`;
const message = "Insert outside text as text (textContent, text nodes or JSX children), never as markup.";

export default [
  { ignores: ["dist/**", "node_modules/**"] },
  {
    files: ["**/*.{ts,tsx,js,mjs}"],
    languageOptions: {
      parser: tseslint.parser,
      parserOptions: { ecmaFeatures: { jsx: true } },
    },
    rules: {
      "no-restricted-properties": [
        "error",
        { object: "document", property: "write", message },
        { object: "document", property: "writeln", message },
        ...markupProps.map((property) => ({ property, message })),
      ],
      "no-restricted-syntax": [
        "error",
        // el["innerHTML"], el[`innerHTML`]
        { selector: `MemberExpression[computed=true][property.value=${markupRe}]`, message },
        {
          selector: `MemberExpression[computed=true] > TemplateLiteral.property > TemplateElement[value.cooked=${markupRe}]`,
          message,
        },
        // Preact sets a prop the element has as a DOM property, so
        // <div innerHTML={x}> parses x as markup like dangerouslySetInnerHTML;
        // the same names as object keys ({ innerHTML: x }, { "innerHTML": x },
        // h("div", props), Object.assign) and in destructuring.
        { selector: `JSXAttribute[name.name=${jsxRe}]`, message },
        { selector: `Property[key.name=${jsxRe}]`, message },
        { selector: `Property[key.value=${jsxRe}]`, message },
      ],
      "no-eval": "error",
      "no-implied-eval": "error",
      "no-new-func": "error",
      "no-script-url": "error",
    },
  },
];
