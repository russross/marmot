Rooms, slots and defaults
=========================

The building key `name` is the room prefix. Show `display_name` when available. A room carries a name, building, capacity and a list of department grants. Use named room tags for groups and local type conventions. A tag alone implies neither room priority nor permission. Keep a floor plan outside the scheduling editor until the service supports that data.

Render `room.departments` as a multi-select of equal peers. Empty means open to every department. Clearing the last entry opens the room. Changing this list requires `AllocateRoom`. Show the effect before saving. Do not infer grants from usage, building or room tags.

For new room choices, use the physical owner's section department. Normal section authority and `SpecifyRoom` still apply. A restricted room outside that department's allocation also needs `OverrideRoomAllocation`, which can be delegated later to a chair. Check room actions on `room/<name>`. Check concrete members reached through tags too. Keep existing options visible even when they cannot be added again. Allocation has no scoring effect and does not confer `PlaceInRoom`. Use the complete draft review for the final decision.

Render a weekly grid using `slot.days`, `slot.start` and `slot.duration`. Bit positions 0 through 6 are Monday through Sunday, with letters MTWRFSU. Start is minutes after midnight. End is exclusive. For example, TR1030+75 meets Tuesday and Thursday at 10:30–11:45. Use numeric fields for geometry. Preserve the supplied name for writes. Slots that touch at an endpoint do not overlap.

Eligibility and actual use
--------------------------

*   `meeting.rooms` and `room_tags` describe permissible physical locations. `slots` and `slot_tags` describe permissible times. Explicit choices and expanded tag members combine by union within each dimension. Prepared `domain.rooms` and `domain.slots` give concrete options.
*   Ordinary tagged slots must fit every applicable attendee's availability. An explicit slot or its namesake tag can bypass ordinary availability windows. A blocked slot always wins. A soft preference only penalizes an eligible choice.
*   `requires_room:true` with an empty room domain prevents placement. `display_only:true` reports a selected room without occupying it. `domain.reserves_room` identifies actual reservations. Roomless synchronous meetings still occupy instructor time. Avoid fictitious Online rooms.
*   A room can belong to the domain but be occupied, restricted by a grant, or too small for registered seat capacities. Show shared-capacity lints and use move review for occupancy and grants. Only an active placement belongs on the room grid.
*   Editing tag membership affects all consumers. Present a review of impacted meetings. Defining a bell schedule edits shared slot and tag records. There is no separate publish switch.

When creating a physical meeting, call `sectionDetails(section, course, meeting)` for the returned `minutes`, `tags` by early/core/late/evening band and `defaultCore`. Offer each tag separately. Apply the client default by omitting both time-selector arrays. Explicit empty arrays express an empty selection. Edits preserve existing choices until the user changes them. A compatible room hint can resolve a core choice.

Half-term, online, alias and Hurricane offerings need explicit attention. Half terms double expected weekly minutes. A split section can have separate component defaults. For a known SI component, one hour is the default. Use the contact-time findings for discrepancies. Historical borrowed rooms can be specific to one exact time. Do not broaden them into general room tags without a scheduling decision.
