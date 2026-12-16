# Project Documentation Rules

These rules are specific to this project and extend the universal quality rules
enforced by all doc-writer agents. Edit this file to add project-specific
documentation guidelines.

## How Rules Work

- Universal rules (no internal details, working examples, consistent structure,
  cross-references, persona calibration) are always enforced and cannot be
  overridden.
- Rules in this file are additive — they add project-specific requirements on
  top of the universal baseline.
- Write rules as natural language instructions. Agents interpret them directly.
- Be specific. "Use clear language" is too vague. "Always include a Requirements
  section in how-to guides listing minimum dependency versions" is actionable.

## Project Rules

<!-- Add your project-specific documentation rules below. Examples: -->

<!-- - Always include a "Requirements" section in how-to guides listing minimum versions -->
<!-- - Use American English spelling throughout -->
<!-- - Code examples must show error handling, not just the happy path -->
<!-- - Reference the changelog entry when documenting breaking changes -->
<!-- - Include performance characteristics in reference pages for I/O operations -->
<!-- - Prefer async examples over sync when both are available -->

- Keep the home page (`docs/index.rst`) to an introduction: what a semantic layer is, what this extension does, a short list of its main features grouped by area, and the navigation cards. Don't add a link or sentence there for each new feature, recent change or release; new features go in their how-to and reference pages, the how-to index and the changelog. Add a home-page feature bullet only when a release adds a whole new area that none of the existing bullets covers.
