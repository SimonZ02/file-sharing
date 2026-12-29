# file-sharing

## Compile and Run  
Receiver:
`cargo run`

Scan to discover:
`cargo run -- scan`

Sender:
`cargo run -- <name|id> <file_path>` 

List saved peers:
`cargo run -- peers`

Save a device:
`cargo run -- save <name> <id>`

Forget a device:
`cargo run -- forget <name>`

To test the scan functionnality on the same device, Create a new directory
`mkdir -p ~/device2 && cd ~/device2`

From there scan using the manifest-path to your Cargo.toml:
`cargo run --manifest-path ~/pathto/Cargo.toml -- scan `

