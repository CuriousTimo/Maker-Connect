-- Who started a job, as a person (crate::quota counts their hours); older jobs have none.
ALTER TABLE jobs ADD COLUMN by_user bigint;
