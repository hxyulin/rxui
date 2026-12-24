# Rules for standard widgets

This page is for people who add or change a widget in RXUI. The widgets themselves are
described in [controls](controls.md), [search and lists](search-and-lists.md),
[tables](tables.md), [forms and feedback](forms-and-feedback.md) and
[overlays and commands](overlays-and-commands.md).

## Principles

- **Controlled.** The application owns every value and receives typed proposals through a
  `Listener`, as with `select`, `slider` and `tabs`. Interaction state that is not
  application data, such as open, highlight and timers, belongs to the placement through
  `ViewContext::use_keyed_state`. Builders with such state take `cx` and have a `_keyed`
  variant for loops.
- **One rule for event names.** `on_change` proposes a new value for state the application
  owns, such as the selected tab, a list's selection or whether a disclosure is expanded.
  `on_open` asks the application to open an item, such as a file, and proposes no value. Any
  other verb names a different thing that happens, or the part of a control that it happens
  to: `on_query`, `on_choose`, `on_sort`, `on_resize`, `on_close`, `on_dismiss`,
  `on_submit`, `on_action`.
- **Composed from existing parts.** Buttons supply focus, Tab stops, activation and the
  hover, pressed and disabled paint. Popovers supply placement and dismissal. `list_row`,
  theme tokens, text roles, elevation and density supply the look. A new widget should not
  need new painting code unless it draws vector content.
- **Themed.** Sizes come from `ThemeMetrics` and colors from `ThemeColor` tokens, so that a
  compact theme shrinks everything consistently. Nothing hard-codes a color.
- **Accessible.** Every widget has a `SemanticRole`, an accessible name and the platform's
  keyboard pattern for that role.
- **General-purpose.** An editor, a command palette or quick open belongs in the application
  and is composed from these widgets.

## Reasons for some choices

- `segmented` takes no `cx`, because it holds no state of its own. Its arrow keys stop at the
  ends, so that a toolbar around it receives them.
- The matchers of a combobox are unit structs, because `Matcher` is a trait and applications
  can supply their own. Matched text uses the `Focus` color, because `Accent` is not readable
  as text. The highlight follows the index of an item, because items have no keys.
- `number_field` and `toasts` take `cx`, because the draft text, the repeat of the stepper
  and the clocks of the toasts belong to the placement.
- Number fields have their own `NumberPhase`. The drag phases of `SliderPhase` do not apply
  to them.
- The action of a toast is a caption that `Toasts::on_action` reports. The list of the
  application then holds data and no elements.
