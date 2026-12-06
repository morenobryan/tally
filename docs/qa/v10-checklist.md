# v10 QA checklist

Manual pass; not yet run. Use a disposable macOS account or VM with synthetic
data, and record the build, macOS version, results, and any failures. Restore
the original language preference after testing.

## Brazilian Portuguese

1. Set the first preferred macOS language to **Português (Brasil)**, quit Tally
   if it is running, and relaunch it. The interface should be in pt-BR.
2. Visit every screen: list and sidebar (project health counts), triage, Day with its week
   strip and held lane, Focus, Waiting, and capture. Exercise populated and empty states.
3. Open each modal and picker, including task details, management, icons and
   keyboard shortcuts; inspect the macOS and context menus, notices, and
   confirmation and error states. Look for leftover English, clipped or
   overflowing labels, and unwanted wrapping at normal window sizes.
4. Inspect weekday and month names in short and long dates. Exercise displayed
   counts at 0, 1, and 2; pt-BR uses singular at 0 and 1, plural at 2.
5. Trigger a domain refusal: start a task when the WIP cap is already full.
   Confirm the notice is in Portuguese and the task remains unchanged.
6. Capture a task with `~tomorrow`; confirm it is filed with tomorrow's due
   date and the token is not part of its title. Date input words remain English.

## Return to English

7. Set the first preferred macOS language to English, quit and relaunch Tally.
   Revisit screens, menus, modals, notices and empty states; confirm the interface
   and app-formatted dates return to English. Check counts at 0, 1, and 2
   (English singular only at 1), and repeat the refusal and capture checks.
