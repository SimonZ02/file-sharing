use std::path::Path;

use iroh::{
    Endpoint,
    endpoint::{Connection, RecvStream, SendStream},
    protocol::{AcceptError, ProtocolHandler, Router},
};
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::{
    ALPN,
    protocol::{Message, read_message, send_message},
};

/*
Receiver: open to receive files.
- starts first and waits to be discovered by senders (like AirDrop)
*/

const TEST_DIR: &str = "test_downloads"; // ist temporär, werden wir dann mit dem UI auswählen denke ich (falls wir das wollen)

pub async fn listen(endpoint: Endpoint) -> anyhow::Result<()> {
    println!("my id: {}", endpoint.id());

    let router = Router::builder(endpoint).accept(ALPN, FileHandler).spawn();
    println!("waiting for senders... (ctrl c to stop)");

    tokio::signal::ctrl_c().await?;
    router.shutdown().await?;
    Ok(())
}

#[derive(Debug, Clone)]
struct FileHandler;

impl ProtocolHandler for FileHandler {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        println!("a sender connected!");

        while let Ok((send, recv)) = connection.accept_bi().await {
            if let Err(e) = handle_transfer(send, recv).await {
                println!("transfer failed: {e}");
            }
        }

        println!("the sender left");
        Ok(())
    }
}

async fn handle_transfer(mut send: SendStream, mut recv: RecvStream) -> anyhow::Result<()> {
    let (file_name, file_size, file_hash) = read_offer(&mut recv).await?;

    let accepted = ask_user(&file_name, file_size).await;

    let message = Message::Answer { accepted };
    send_message(&mut send, &message).await?;

    if !accepted {
        send.finish()?;

        println!("declined by user");
        return Ok(());
    }

    let received = save_file(&file_name, &mut recv).await?;
    let received_path = Path::new(TEST_DIR).join(&file_name);
    let received_hash = crate::file_utils::calculate_file_hash(&received_path)?;

    if received != file_size {
        delete_file(&file_name).await?;

        anyhow::bail!(
            "File size mismatch: expected {} bytes, received {} bytes",
            file_size,
            received
        );
    }

    if received_hash != file_hash {
        let _ = delete_file(&file_name).await;
        anyhow::bail!("File hash does not match! The received file may be corrupted.");
    }

    let reply = format!("saved {} bytes", received);
    if let Err(e) = send.write_all(reply.as_bytes()).await {
        anyhow::bail!("could not reply: {e}");
    }
    send.finish()?;

    Ok(())
}

fn validate_file_name(file_name: &str) -> anyhow::Result<()> {
    if file_name.is_empty()
        || file_name == "."
        || file_name == ".."
        || file_name.contains('/')
        || file_name.contains('\\')
        || file_name
            .chars()
            .any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') || c.is_control())
    {
        anyhow::bail!("Invalid file name: {}", file_name);
    }

    Ok(())
}
async fn read_offer(recv: &mut RecvStream) -> anyhow::Result<(String, u64, String)> {
    let offer = match read_message(recv).await {
        Ok(offer) => offer,
        Err(e) => {
            anyhow::bail!("could not read message: {e}");
        }
    };
    println!("{:?}", offer);

    let (file_name_raw, file_size, file_hash) = match offer {
        Message::Offer { file_name, size, hash } => (file_name, size, hash),
        _ => {
            anyhow::bail!("offer not correct");
        }
    };
    println!("this is the file_name: {}", file_name_raw);

    validate_file_name(&file_name_raw)?;

    let file_name = file_name_raw;

    Ok((file_name, file_size, file_hash))
}

async fn ask_user(file_name: &str, file_size: u64) -> bool {
    println!(
        "received an offer: file_name = {} and size = {}",
        file_name, file_size
    );
    println!("Do you want to receive this file [y/n]?");

    let mut stdin = BufReader::new(tokio::io::stdin()).lines();

    let answer = match stdin.next_line().await {
        Ok(Some(answer)) => answer,
        Ok(None) => String::new(),
        Err(e) => {
            println!("could not read input: {e}");
            String::new()
        }
    };

    let accepted = match answer.trim().to_lowercase().as_str() {
        "yes" | "y" | "ye" | "ys" => true,
        _ => false,
    };

    accepted
}

async fn save_file(file_name: &str, recv: &mut RecvStream) -> anyhow::Result<u64> {
    tokio::fs::create_dir_all(TEST_DIR).await?;

    let final_path = Path::new(TEST_DIR).join(file_name);

    let received = copy_to_file(recv, &final_path).await?;

    println!("saved {} bytes as {}", received, file_name);

    Ok(received)
}

async fn copy_to_file<R>(recv: &mut R, final_path: &Path) -> anyhow::Result<u64>
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(final_path)
        .await?;

    let received = match tokio::io::copy(recv, &mut file).await {
        Ok(received) => received,
        Err(e) => {
            drop(file);
            let _ = tokio::fs::remove_file(final_path).await;
            anyhow::bail!("File transfer failed: {}", e);
        }
    };

    Ok(received)
}
async fn delete_file(file_name: &str) -> anyhow::Result<()> {
    let file_path = Path::new(TEST_DIR).join(file_name);

    tokio::fs::remove_file(&file_path).await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_file_name_accepts_normal_name() {
        let result = validate_file_name("foto.png");

        assert!(result.is_ok());
    }

    #[test]
    fn test_validate_file_name_rejects_parent_directory() {
        let result = validate_file_name("../foto.png");

        assert!(result.is_err());
    }

    #[test]
    fn test_validate_file_name_rejects_windows_path() {
        let result = validate_file_name(r"..\foto.png");

        assert!(result.is_err());
    }

    #[test]
    fn test_validate_file_name_rejects_empty_name() {
        let result = validate_file_name("");

        assert!(result.is_err());
    }

    #[test]
    fn test_validate_file_name_rejects_subfolder() {
        let result = validate_file_name("ordner/foto.png");

        assert!(result.is_err());
    }

    #[test]
    fn test_validate_file_name_rejects_dot_names() {
        assert!(validate_file_name(".").is_err());
        assert!(validate_file_name("..").is_err());
    }

    #[test]
    fn test_validate_file_name_rejects_invalid_characters() {
        assert!(validate_file_name("foto?.png").is_err());
        assert!(validate_file_name("bericht*.pdf").is_err());
        assert!(validate_file_name("datei:name.txt").is_err());
    }

    #[test]
    fn test_validate_file_name_rejects_control_characters() {
        assert!(validate_file_name("foto\n.png").is_err());
        assert!(validate_file_name("bericht\t.pdf").is_err());
    }

    struct FailingReader {
        sent_data: bool,
    }

    impl tokio::io::AsyncRead for FailingReader {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            if !self.sent_data {
                buf.put_slice(b"partial content");
                self.sent_data = true;
                std::task::Poll::Ready(Ok(()))
            } else {
                std::task::Poll::Ready(Err(std::io::Error::other("simulated transfer failure")))
            }
        }
    }

    #[tokio::test]
    async fn test_delete_file() {
        let file_name = "test_delete_file.txt";
        let file_path = Path::new(TEST_DIR).join(file_name);

        // Create a test file
        tokio::fs::create_dir_all(TEST_DIR).await.unwrap();
        tokio::fs::write(&file_path, "test content").await.unwrap();

        // Delete the test file
        delete_file(file_name).await.unwrap();

        // Check that the file no longer exists
        assert!(!file_path.exists());
    }

    #[tokio::test]
    async fn test_save_file_does_not_overwrite() {
        let file_name = "test_existing_file.txt";
        let file_path = Path::new(TEST_DIR).join(file_name);

        // Create a file with existing content
        tokio::fs::create_dir_all(TEST_DIR).await.unwrap();
        tokio::fs::write(&file_path, "original content")
            .await
            .unwrap();

        // Try to create the same file again
        let result = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file_path)
            .await;

        // Check that creating the file failed
        assert!(result.is_err());

        // Check that the original content is still there
        let content = tokio::fs::read_to_string(&file_path).await.unwrap();

        assert_eq!(content, "original content");

        // Clean up
        tokio::fs::remove_file(&file_path).await.unwrap();
    }

    #[tokio::test]
    async fn test_incomplete_transfer_deletes_file() {
        let file_name = "test_incomplete_transfer.txt";
        let file_path = Path::new(TEST_DIR).join(file_name);

        tokio::fs::create_dir_all(TEST_DIR).await.unwrap();

        // Remove an old test file if it exists
        let _ = tokio::fs::remove_file(&file_path).await;

        // Create a reader that fails during transfer
        let mut reader = FailingReader { sent_data: false };

        // Try to copy the data
        let result = copy_to_file(&mut reader, &file_path).await;

        // Check that the transfer failed
        assert!(result.is_err());

        // Check that the incomplete file was deleted
        assert!(!file_path.exists());
    }
}
