# `worth-store-physical-observations`

This crate streams bounded integrity reports from a managed Store scrub
handle. Use `facade::write_observation_report` for raw media windows and
`facade::write_selected_record_observation_report` for protected selected
records. Store owns admission, acquisition and the scrub cursor. The output
is descriptive and carries no read, recovery or repair authority.
