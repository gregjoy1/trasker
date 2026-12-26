# The event log records writes only

The log records each successful write. It does not record reads or refused commands. For an incident, it shows who changed what, when and why. It cannot show which information an actor read. We accept this limit to keep the log small and every read free of a write.
